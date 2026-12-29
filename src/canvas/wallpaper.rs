//! The decoder and file live only on a worker. Retain ordinary pixels for
//! device resets and WM_PRINTCLIENT, and one bitmap per render target.
use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, Prefix};
use std::ptr::null;

use anyhow::{Context, ensure};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Shell::PathIsNetworkPathW;

use super::*;

#[cfg(test)]
#[path = "wallpaper_tests.rs"]
mod tests;

pub struct Wallpaper {
    size: D2D_SIZE_U,
    pixels: Vec<u8>,
}

fn local_path(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
        return false;
    };
    // Also exclude mapped shares. Pass only the drive root to the shell API.
    let root = [drive as u16, ':' as u16, '\\' as u16, 0];
    path.is_absolute() && !unsafe { PathIsNetworkPathW(PCWSTR(root.as_ptr())).as_bool() }
}

fn fitted_size(width: u32, height: u32) -> anyhow::Result<D2D_SIZE_U> {
    ensure!(
        (1..=16384).contains(&width)
            && (1..=16384).contains(&height)
            && width * height <= 64_000_000,
        "背景图片尺寸超出限制"
    );
    // Bound each retained PBGRA copy to 16 MiB, including square images.
    let edge = width.max(height).max(2048);
    let fit = |n: u32| ((n * 2048 + edge / 2) / edge).max(1);
    Ok(D2D_SIZE_U {
        width: fit(width),
        height: fit(height),
    })
}

/// Cameras may store landscape pixels and use EXIF to specify portrait
/// orientation. Missing or malformed metadata leaves the pixels unchanged.
fn jpeg_transform(frame: &IWICBitmapFrameDecode) -> Option<WICBitmapTransformOptions> {
    let mut value = PROPVARIANT::default();
    // SAFETY: the initialized variant owns the metadata and clears it on drop.
    unsafe {
        frame
            .GetMetadataQueryReader()
            .ok()?
            .GetMetadataByName(w!("/app1/ifd/{ushort=274}"), &mut value)
            .ok()?;
    }
    let flip = WICBitmapTransformFlipHorizontal;
    Some(match u16::try_from(&value).ok()? {
        2 => flip,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        // WIC applies the horizontal flip before the rotation.
        5 => WICBitmapTransformOptions(WICBitmapTransformRotate270.0 | flip.0),
        6 => WICBitmapTransformRotate90,
        7 => WICBitmapTransformOptions(WICBitmapTransformRotate90.0 | flip.0),
        8 => WICBitmapTransformRotate270,
        _ => return None,
    })
}

impl Wallpaper {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        ensure!(local_path(path), "请选择本地图片");
        let file = File::open(path).context("无法打开背景图片")?;
        let metadata = file.metadata()?;
        ensure!(metadata.is_file(), "请选择图片文件");
        ensure!(metadata.len() <= 32 * 1024 * 1024, "背景图片超过 32 MiB");
        // All WIC interfaces are dropped in decode() before this worker
        // releases its COM apartment, including on a decoding error.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        let result = Self::decode(&file);
        unsafe { CoUninitialize() };
        result
    }

    fn decode(file: &File) -> anyhow::Result<Self> {
        // SAFETY: the file handle stays open through CopyPixels. WIC writes
        // into a checked, tightly packed 32-bit buffer owned by the caller.
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let decoder = factory
                .CreateDecoderFromFileHandle(
                    file.as_raw_handle() as usize,
                    null(),
                    WICDecodeMetadataCacheOnDemand,
                )
                .context("无法识别背景图片")?;
            let format = decoder.GetContainerFormat()?;
            ensure!(
                [
                    GUID_ContainerFormatPng,
                    GUID_ContainerFormatJpeg,
                    GUID_ContainerFormatBmp
                ]
                .contains(&format),
                "请选择 PNG、JPEG 或 BMP 图片"
            );
            let frame = decoder.GetFrame(0)?;
            let (mut width, mut height) = (0, 0);
            frame.GetSize(&mut width, &mut height)?;
            let mut size = fitted_size(width, height)?;
            let mut source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &frame)?;
            if size.width != width || size.height != height {
                let scaler = factory.CreateBitmapScaler()?;
                scaler.Initialize(
                    &source,
                    size.width,
                    size.height,
                    WICBitmapInterpolationModeFant,
                )?;
                source = scaler.into();
            }
            // Rotate only the downscaled image to bound the working set.
            if format == GUID_ContainerFormatJpeg
                && let Some(transform) = jpeg_transform(&frame)
            {
                let rotated = factory.CreateBitmapFlipRotator()?;
                rotated.Initialize(&source, transform)?;
                rotated.GetSize(&mut size.width, &mut size.height)?;
                source = rotated.into();
            }
            let stride = size.width * 4;
            let mut pixels = vec![0; (stride * size.height) as usize];
            source
                .CopyPixels(null(), stride, &mut pixels)
                .context("无法解码背景图片")?;
            Ok(Self { size, pixels })
        }
    }
}

impl Canvas {
    pub fn has_wallpaper(&self) -> bool {
        self.wallpaper.is_some()
    }

    pub fn set_wallpaper(&mut self, image: Option<&Wallpaper>) -> Result<()> {
        // Create first so an upload failure leaves the old image and panes intact.
        self.wallpaper = if let Some(image) = image {
            // SAFETY: CreateBitmap copies all rows before returning. At 96 DPI
            // source coordinates are image pixels regardless of the window DPI.
            Some(unsafe {
                self.d2d.CreateBitmap(
                    image.size,
                    Some(image.pixels.as_ptr().cast()),
                    image.size.width * 4,
                    &D2D1_BITMAP_PROPERTIES {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.,
                        dpiY: 96.,
                    },
                )?
            })
        } else {
            None
        };
        if let Some(panes) = &mut self.panes {
            panes.get_mut().clear();
        }
        Ok(())
    }

    pub fn draw_wallpaper(&self, area: Rect, opacity: f32) {
        let Some(bitmap) = &self.wallpaper else {
            return;
        };
        if area.w <= 0. || area.h <= 0. || opacity <= 0. {
            return;
        }
        unsafe {
            let size = bitmap.GetSize();
            let source = rect(0., 0., size.width, size.height);
            let fit = (source.w / area.w).min(source.h / area.h);
            let crop = source.center(area.w * fit, area.h * fit);
            self.d2d.DrawBitmap(
                bitmap,
                Some(&bounds(area)),
                opacity.min(1.),
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                Some(&bounds(crop)),
            );
        }
    }
}
