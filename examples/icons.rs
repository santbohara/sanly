//! Renders `assets/logo.svg` into the icons the packages use.
//! Run on Linux after changing the logo: `cargo run --example icons`.

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use resvg::{tiny_skia, usvg};

    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let tree = usvg::Tree::from_data(
        &std::fs::read(assets.join("logo.svg"))?,
        &usvg::Options::default(),
    )?;
    let render = |size: u32| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut pixmap = tiny_skia::Pixmap::new(size, size).ok_or("bad size")?;
        let scale = size as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        Ok(pixmap.encode_png()?)
    };

    std::fs::create_dir_all(assets.join("icons"))?;
    for size in [48, 128, 256] {
        std::fs::write(
            assets.join(format!("icons/sanly-{size}.png")),
            render(size)?,
        )?;
    }

    // An .ico file is a small directory followed by one PNG per size.
    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 256];
    let images: Vec<Vec<u8>> = sizes.iter().map(|&s| render(s)).collect::<Result<_, _>>()?;
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut offset = 6 + 16 * sizes.len();
    for (&size, image) in sizes.iter().zip(&images) {
        let byte = (size % 256) as u8; // 0 stands for 256.
        ico.extend([byte, byte, 0, 0, 1, 0, 32, 0]);
        ico.extend((image.len() as u32).to_le_bytes());
        ico.extend((offset as u32).to_le_bytes());
        offset += image.len();
    }
    ico.extend(images.concat());
    std::fs::write(assets.join("sanly.ico"), ico)?;
    println!("icons written to {}", assets.display());
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Run this on Linux.");
}
