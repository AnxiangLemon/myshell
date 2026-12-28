//! Embed a multi-size terminal mark without shipping a separate asset directory.
use std::path::PathBuf;
use std::{env, fs};

#[path = "src/mark.rs"]
mod mark;

fn pixel(x: f32, y: f32) -> [u8; 4] {
    // Dark slate tile with a one-unit rim. Draw each mark at the pixel
    // size requested by Explorer instead of rescaling a small source icon.
    let edge = ((x - 16.).abs() - 8.)
        .max(0.)
        .hypot(((y - 16.).abs() - 8.).max(0.));
    if edge > 7.4 {
        return [0; 4];
    }
    let dy = (y - 16.).abs();
    let along = ((x - 8.3 + 6.0 - dy) * 0.5).clamp(0., 6.);
    let arrow = (x - 8.3 - along).hypot(dy - 6. + along);
    let bar = (x - x.clamp(17.2, 23.9)).hypot(y - 22.);
    let color = if arrow <= 1.55 {
        mark::CHEVRON
    } else if bar <= 1.42 {
        mark::BAR
    } else if edge > 6.6 {
        mark::RIM
    } else {
        mark::SURFACE
    };
    let [_, r, g, b] = color.to_be_bytes();
    [r, g, b, 255]
}

fn bitmap(n: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let mut sum = [0u32; 4];
            for i in 0..4 {
                for j in 0..4 {
                    let point =
                        |k, offset| (k as f32 + (offset as f32 + 0.5) / 4.) * 32. / n as f32;
                    for (acc, channel) in sum.iter_mut().zip(pixel(point(x, i), point(y, j))) {
                        *acc += channel as u32;
                    }
                }
            }
            // ICO stores straight alpha. Transparent samples should not
            // darken the antialiased edge against a light Windows desktop.
            let samples = (sum[3] / 255).max(1);
            pixels.extend(sum[..3].iter().map(|v| (v / samples) as u8));
            pixels.push((sum[3] / 16) as u8);
        }
    }
    // Windows decodes PNG icon resources natively. Keep all nine DPI sizes
    // without embedding uncompressed pixel arrays or a runtime image codec.
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, n, n);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    data
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/mark.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut images = Vec::new();
    for size in sizes {
        let image = bitmap(size);
        ico.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((image.len() as u32).to_le_bytes());
        ico.extend(((6 + 16 * sizes.len() + images.len()) as u32).to_le_bytes());
        images.extend(image);
    }
    ico.extend(images);
    let icon = out.join("myshell.ico");
    fs::write(&icon, ico).unwrap();
    let rc = out.join("native.rc");
    let version = env!("CARGO_PKG_VERSION");
    let parts = version.replace('.', ",");
    fs::write(
        &rc,
        format!(
            r#"1 ICON "{}"
1 VERSIONINFO
FILEVERSION {parts},0
PRODUCTVERSION {parts},0
FILETYPE 1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "FileDescription", "myshell"
            VALUE "InternalName", "myshell"
            VALUE "FileVersion", "{version}"
            VALUE "ProductName", "myshell"
            VALUE "ProductVersion", "{version}"
            VALUE "OriginalFilename", "myshell.exe"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#,
            icon.display().to_string().replace('\\', "/")
        ),
    )
    .unwrap();
    embed_resource::compile(&rc, embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
