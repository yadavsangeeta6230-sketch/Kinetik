use std::{env, fs, io::Cursor, path::PathBuf};

const PLATINUM: &str = r##"<defs>
  <linearGradient id="platinum" x1="0" y1="0" x2="1" y2="1">
    <stop stop-color="#F8FAFC"/>
    <stop offset="1" stop-color="#CBD5E1"/>
  </linearGradient>
</defs>"##;
const ACCENT: &str = r##"<path d="M16.9 5.5 10.6 12l6.6 6.5" fill="none" stroke="#22D3EE" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"##;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let brand = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../../assets/brand");
    let source = brand.join("kinetik_mark.svg");
    println!("cargo:rerun-if-changed={}", source.display());
    let mark = fs::read_to_string(source)?;
    let start = mark.find('>').ok_or("Missing SVG root")? + 1;
    let end = mark.rfind("</svg>").ok_or("Missing SVG end tag")?;
    let source_paths = mark[start..end].trim();
    let platinum_paths = source_paths.replace("#F8FAFC", "url(#platinum)");
    let badge = r##"<rect x=".55" y=".55" width="22.9" height="22.9" rx="5.25" fill="#0D1017" stroke="#334155" stroke-width=".75"/>
<rect x="1.25" y="1.25" width="21.5" height="21.5" rx="4.6" fill="none" stroke="#1E293B" stroke-width=".5"/>"##;
    let app_svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">
{PLATINUM}{badge}<g>{platinum_paths}{ACCENT}</g></svg>"#
    );
    let app_tree = resvg::usvg::Tree::from_str(&app_svg, &resvg::usvg::Options::default())?;
    let tray_outline = source_paths
        .replace("#F8FAFC", "#0D1017")
        .replace("stroke-width=\"2.1\"", "stroke-width=\"3.5\"");
    let tray_svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">
{PLATINUM}<g>{tray_outline}{platinum_paths}{ACCENT}</g></svg>"#
    );
    let tray_tree = resvg::usvg::Tree::from_str(&tray_svg, &resvg::usvg::Options::default())?;

    let render = |tree: &resvg::usvg::Tree, size| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).ok_or("Invalid icon size")?;
        let scale = size as f32 / 24.0;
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
