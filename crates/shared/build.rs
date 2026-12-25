use std::{env, fs, io::Cursor, path::PathBuf};

const BACKDROP: &str = r##"<defs>
  <linearGradient id="fm-bg" x1="0" y1="0" x2="256" y2="256" gradientUnits="userSpaceOnUse">
    <stop offset="0" stop-color="#1E293B"/>
    <stop offset="0.55" stop-color="#131B2B"/>
    <stop offset="1" stop-color="#0B111E"/>
  </linearGradient>
  <radialGradient id="fm-glow" cx="50%" cy="50%" r="48%">
    <stop offset="0" stop-color="#FBBF24" stop-opacity="0.30"/>
    <stop offset="0.55" stop-color="#F43F5E" stop-opacity="0.16"/>
    <stop offset="1" stop-color="#0B111E" stop-opacity="0"/>
  </radialGradient>
  <linearGradient id="fm-border" x1="0" y1="0" x2="256" y2="256" gradientUnits="userSpaceOnUse">
    <stop offset="0" stop-color="#FDE68A" stop-opacity="0.50"/>
    <stop offset="0.5" stop-color="#475569" stop-opacity="0.35"/>
    <stop offset="1" stop-color="#FB7185" stop-opacity="0.50"/>
  </linearGradient>
  <clipPath id="fm-clip"><rect x="10" y="10" width="236" height="236" rx="54"/></clipPath>
</defs>
<g clip-path="url(#fm-clip)">
  <rect x="10" y="10" width="236" height="236" rx="54" fill="url(#fm-bg)"/>
  <rect x="10" y="10" width="236" height="236" rx="54" fill="url(#fm-glow)"/>
</g>
<rect x="10" y="10" width="236" height="236" rx="54" fill="none" stroke="url(#fm-border)" stroke-width="3"/>"##;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let brand = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../../assets/brand");
    let source = brand.join("kinetik_mark.svg");
    println!("cargo:rerun-if-changed={}", source.display());
    let mark = fs::read_to_string(source)?;
    let start = mark.find('>').ok_or("Missing SVG root")? + 1;
    let end = mark.rfind("</svg>").ok_or("Missing SVG end tag")?;
    let inner = mark[start..end].trim();

    let app_svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256" fill="none">
{BACKDROP}
{inner}
</svg>"#
    );
    let app_tree = resvg::usvg::Tree::from_str(&app_svg, &resvg::usvg::Options::default())?;

    let tray_svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256" fill="none">
{inner}
</svg>"#
    );
    let tray_tree = resvg::usvg::Tree::from_str(&tray_svg, &resvg::usvg::Options::default())?;

    let render = |tree: &resvg::usvg::Tree, size| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).ok_or("Invalid icon size")?;
        let scale = size as f32 / 256.0;
        resvg::render(
            tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        Ok(pixmap.encode_png()?)
    };
    write_if_changed(brand.join("kinetik_logo_512.png"), &render(&app_tree, 512)?)?;
    write_if_changed(brand.join("kinetik_tray.png"), &render(&tray_tree, 32)?)?;
    let mut directory = ico::IconDir::new(ico::ResourceType::Icon);
    for size in [16, 24, 32, 48, 64, 256] {
        let image = ico::IconImage::read_png(Cursor::new(render(&app_tree, size)?))?;
        directory.add_entry(ico::IconDirEntry::encode(&image)?);
    }
    let mut icon = Vec::new();
    directory.write(&mut icon)?;
    write_if_changed(brand.join("kinetik_app.ico"), &icon)?;
    Ok(())
}

fn write_if_changed(path: PathBuf, bytes: &[u8]) -> std::io::Result<()> {
    if fs::read(&path).ok().as_deref() != Some(bytes) {
        fs::write(path, bytes)?;
    }
    Ok(())
}
