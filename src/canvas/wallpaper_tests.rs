use std::os::windows::fs::OpenOptionsExt;

use super::*;
use crate::canvas::tests::with_bitmap;

#[path = "wallpaper_grid_tests.rs"]
mod wallpaper_grid_tests;

#[test]
fn worker_scales_a_local_bmp_and_releases_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("背景 测试.bmp");
    // 24-bit BGR, two uniform rows, already DWORD-aligned.
    let mut bmp = vec![0u8; 54];
    bmp[0..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&(54u32 + 4096 * 2 * 3).to_le_bytes());
    bmp[10] = 54;
    bmp[14] = 40;
    bmp[18..22].copy_from_slice(&4096u32.to_le_bytes());
    bmp[22] = 2;
    bmp[26] = 1;
    bmp[28] = 24;
    bmp.extend([23, 91, 179].repeat(4096 * 2));
    std::fs::write(&path, bmp).unwrap();
    let input = path.clone();
    let image = std::thread::spawn(move || Wallpaper::load(&input))
        .join()
        .unwrap()
        .unwrap();
    assert_eq!((image.size.width, image.size.height), (2048, 1));
    assert_eq!(image.pixels.len(), 2048 * 4);
    assert!(
        image
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [23, 91, 179, 255])
    );
    File::options()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
}

#[test]
fn translucent_png_decodes_to_premultiplied_bgra() {
    // One red pixel with alpha 128.
    let png = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 24, 87, 99, 248, 207, 192, 208, 0,
        0, 4, 129, 1, 128, 3, 144, 104, 240, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("red.png");
    std::fs::write(&path, png).unwrap();
    let image = Wallpaper::load(&path).unwrap();
    assert_eq!(image.pixels, [0, 0, 128, 128]);
}

#[test]
fn jpeg_orientation_is_applied_before_center_cropping() {
    // A 16x8 grayscale JPEG with one dark and one light 8x8 block.
    // EXIF orientation 6 puts the left block at the top of a portrait.
    let mut jpg = b"\xff\xd8\xff\xe1\x00\x22Exif\0\0II\x2a\0\x08\0\0\0".to_vec();
    jpg.extend([1, 0, 18, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]);
    jpg.extend([255, 219, 0, 67, 0]);
    jpg.extend([64; 64]);
    jpg.extend([255, 192, 0, 11, 8, 0, 8, 0, 16, 1, 1, 17, 0]);
    jpg.extend([255, 196, 0, 39, 0, 1, 1]);
    jpg.extend([0; 14]);
    jpg.extend([4, 5, 16, 1]);
    jpg.extend([0; 16]);
    jpg.extend([255, 218, 0, 8, 1, 1, 0, 0, 63, 0, 0x1a, 0xc3, 255, 217]);
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("portrait.jpg");
    std::fs::write(&path, jpg).unwrap();
    let image = Wallpaper::load(&path).unwrap();
    assert_eq!((image.size.width, image.size.height), (8, 16));
    assert!(image.pixels[0] < 64);
    assert!(image.pixels[8 * 15 * 4] > 192);
}

#[test]
fn invalid_remote_or_oversized_images_are_rejected() {
    for path in [
        r"\\server\share\image.png",
        r"\\?\UNC\server\share\image.jpg",
        r"\\.\pipe\image",
        "https://example.invalid/image.png",
        "relative.jpg",
    ] {
        assert!(!local_path(Path::new(path)));
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("bad.png");
    std::fs::write(&path, b"not an image").unwrap();
    assert!(Wallpaper::load(&path).is_err());
    for (w, h) in [(0, 1), (1, 0), (u32::MAX, u32::MAX), (8192, 8192)] {
        assert!(fitted_size(w, h).is_err());
    }
    let thin = fitted_size(1, 16384).unwrap();
    assert_eq!((thin.width, thin.height), (1, 2048));
}

#[test]
fn bitmap_covers_only_the_requested_area_and_can_be_cleared() {
    with_bitmap(12, 12, |canvas, pixels| {
        // The middle two columns are half-transparent green. The opaque
        // blue sides should be cropped when filling a square target.
        let mut row = [255, 0, 0, 255].repeat(8);
        row[12..20].copy_from_slice(&[0, 128, 0, 128, 0, 128, 0, 128]);
        let image = Wallpaper {
            size: D2D_SIZE_U {
                width: 8,
                height: 2,
            },
            pixels: row.repeat(2),
        };
        let square = rect(4., 4., 2. * canvas.pixel, 2. * canvas.pixel);
        assert!(!canvas.has_wallpaper());
        canvas.set_wallpaper(Some(&image)).unwrap();
        assert!(canvas.has_wallpaper());
        canvas.begin(0xff0000);
        canvas.draw_wallpaper(square, 0.5);
        canvas.end().unwrap();
        let data = pixels();
        for (i, pixel) in data.into_iter().enumerate() {
            let inside = (5..7).contains(&(i % 12)) && (5..7).contains(&(i / 12));
            assert_eq!(pixel & 0xffffff, if inside { 0xbf4000 } else { 0xff0000 });
        }
        canvas.set_wallpaper(None).unwrap();
        assert!(!canvas.has_wallpaper());
        canvas.begin(0x112233);
        canvas.draw_wallpaper(square, 1.);
        canvas.end().unwrap();
        assert!(pixels().iter().all(|p| p & 0xffffff == 0x112233));
    });
}
