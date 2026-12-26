use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use eframe::egui::{
    self, Align, Align2, Color32, FontFamily, FontId, Image, Layout, Mesh, Painter, Pos2, Rect,
    Response, Sense, Stroke, StrokeKind, TextWrapMode, Ui, UiBuilder, Vec2, pos2, vec2,
};
use kinetikwall_shared::{AccentColor, ThemeMode};

pub const TEXT: Color32 = Color32::from_rgb(248, 244, 238);
pub const MUTED: Color32 = Color32::from_rgb(176, 166, 152);
pub const EDGE: Color32 = Color32::from_rgb(72, 54, 34);
pub const ACCENT: Color32 = Color32::from_rgb(245, 158, 11);
const HOVER: Color32 = Color32::from_rgba_premultiplied(38, 26, 14, 26);

static LIGHT_MODE: AtomicBool = AtomicBool::new(false);
static ACCENT_ID: AtomicU8 = AtomicU8::new(2);

fn current_accent() -> AccentColor {
    match ACCENT_ID.load(Ordering::Relaxed) {
        1 => AccentColor::Emerald,
        2 => AccentColor::Amber,
        3 => AccentColor::Purple,
        4 => AccentColor::Rose,
        _ => AccentColor::Cyan,
    }
}

pub fn is_light() -> bool {
    LIGHT_MODE.load(Ordering::Relaxed)
}

pub fn fg() -> Color32 {
    if is_light() {
        Color32::from_rgb(20, 22, 28)
    } else {
        TEXT
    }
}

pub fn muted() -> Color32 {
    if is_light() {
        Color32::from_rgb(88, 96, 112)
    } else {
        MUTED
    }
}

pub fn edge() -> Color32 {
    if is_light() {
        Color32::from_rgb(208, 213, 222)
    } else {
        EDGE
    }
}

pub fn accent_color() -> Color32 {
    let [r, g, b] = current_accent().rgb();
    Color32::from_rgb(r, g, b)
}

pub fn badge(p: &Painter, pos: Pos2, label: &str, bg: Color32, text_color: Color32) {
    let font = FontId::new(10.0, FontFamily::Proportional);
    let galley = p.layout_no_wrap(label.to_string(), font, text_color);
    let r = Rect::from_min_size(pos, vec2(galley.size().x + 12.0, 19.0));
    p.rect_filled(r, 6, bg);
    p.galley(
        pos2(r.left() + 6.0, r.center().y - galley.size().y * 0.5),
        galley,
        text_color,
    );
}

pub fn style(ctx: &egui::Context) {
    if let Some(windows) = std::env::var_os("WINDIR")
        && let Ok(font) = std::fs::read(std::path::PathBuf::from(windows).join("Fonts/segoeui.ttf"))
    {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            "Segoe UI".into(),
            std::sync::Arc::new(egui::FontData::from_owned(font)),
        );
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "Segoe UI".into());
        ctx.set_fonts(fonts);
    }
    apply(ctx, ThemeMode::Dark, AccentColor::Amber);
}

pub fn apply_if_changed(ctx: &egui::Context, theme: ThemeMode, accent: AccentColor) {
    let want_light = theme == ThemeMode::Light;
    let want_id = match accent {
        AccentColor::Cyan => 0,
        AccentColor::Emerald => 1,
        AccentColor::Amber => 2,
        AccentColor::Purple => 3,
        AccentColor::Rose => 4,
    };
    if LIGHT_MODE.load(Ordering::Relaxed) != want_light
        || ACCENT_ID.load(Ordering::Relaxed) != want_id
    {
        apply(ctx, theme, accent);
    }
}

pub fn apply(ctx: &egui::Context, theme: ThemeMode, accent: AccentColor) {
    let is_light = theme == ThemeMode::Light;
    LIGHT_MODE.store(is_light, Ordering::Relaxed);
    ACCENT_ID.store(
        match accent {
            AccentColor::Cyan => 0,
            AccentColor::Emerald => 1,
            AccentColor::Amber => 2,
            AccentColor::Purple => 3,
            AccentColor::Rose => 4,
        },
        Ordering::Relaxed,
    );
    let [ar, ag, ab] = accent.rgb();
    let accent_rgb = Color32::from_rgb(ar, ag, ab);
    let mut value = (*ctx.global_style()).clone();
    if is_light {
        value.visuals = egui::Visuals::light();
        value.visuals.override_text_color = Some(Color32::from_rgb(15, 23, 42));
        value.visuals.panel_fill = Color32::TRANSPARENT;
        value.visuals.window_fill = Color32::from_rgb(241, 245, 249);
        value.visuals.extreme_bg_color = Color32::from_rgb(226, 232, 240);
        value.visuals.widgets.inactive.bg_fill = Color32::from_rgb(226, 232, 240);
        value.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(226, 232, 240);
        value.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(148, 163, 184));
        value.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(15, 23, 42));
    } else {
        value.visuals = egui::Visuals::dark();
        value.visuals.override_text_color = Some(TEXT);
        value.visuals.panel_fill = Color32::TRANSPARENT;
        value.visuals.window_fill = Color32::from_rgb(16, 13, 11);
        value.visuals.extreme_bg_color = Color32::from_rgb(12, 10, 8);
        value.visuals.widgets.inactive.bg_fill = Color32::from_rgb(29, 23, 18);
        value.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(29, 23, 18);
        value.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, EDGE);
        value.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    }
    value.visuals.selection.bg_fill = accent_rgb;
    value.visuals.slider_trailing_fill = true;
    value.spacing.item_spacing = vec2(8.0, 8.0);
    value.spacing.button_padding = vec2(9.0, 5.0);
    value.spacing.slider_width = 115.0;
    ctx.set_global_style(value);
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

pub fn text(painter: &Painter, at: Pos2, align: Align2, label: &str, size: f32, color: Color32) {
    painter.text(
        at,
        align,
        label,
        FontId::new(size, FontFamily::Proportional),
        color,
    );
}

pub fn clipped_text(painter: &Painter, r: Rect, label: &str, size: f32, color: Color32) {
    let galley = painter.layout_job(egui::text::LayoutJob {
        wrap: egui::text::TextWrapping {
            max_width: r.width(),
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        },
        ..egui::text::LayoutJob::simple_singleline(label.into(), FontId::proportional(size), color)
    });
    painter.galley(
        pos2(r.left(), r.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
}

pub fn background(p: &Painter, r: Rect, nav: Rect, inspector: Rect, header: Rect) {
    let is_light = LIGHT_MODE.load(Ordering::Relaxed);
    let [ar, ag, ab] = current_accent().rgb();
    let mesh_color = |x: f32, y: f32| {
        if is_light {
            let mut rgb = [241.0, 245.0, 249.0];
            let glow = (-(f32::powi(x - 0.15, 2) + f32::powi(y - 0.55, 2)) * 18.0).exp();
            rgb[0] = (rgb[0] + (ar as f32 - rgb[0]) * glow * 0.10).min(255.0);
            rgb[1] = (rgb[1] + (ag as f32 - rgb[1]) * glow * 0.10).min(255.0);
            rgb[2] = (rgb[2] + (ab as f32 - rgb[2]) * glow * 0.10).min(255.0);
            return Color32::from_rgba_unmultiplied(rgb[0] as u8, rgb[1] as u8, rgb[2] as u8, 242);
        }
        let blobs = [
            (0.10, 0.52, 16.0, [ar as f32 * 0.20, ag as f32 * 0.14, ab as f32 * 0.08]),
            (0.84, 0.12, 20.0, [ar as f32 * 0.16, ag as f32 * 0.10, ab as f32 * 0.05]),
            (0.55, 0.96, 15.0, [34.0, 20.0, 9.0]),
        ];
        let mut rgb = [12.0, 10.0, 9.0];
        for (cx, cy, falloff, shade) in blobs {
            let glow = (-(f32::powi(x - cx, 2) + f32::powi(y - cy, 2)) * falloff).exp();
            for i in 0..3 {
                rgb[i] = (rgb[i] + shade[i] * glow).min(255.0);
            }
        }
        Color32::from_rgba_unmultiplied(rgb[0] as u8, rgb[1] as u8, rgb[2] as u8, 240)
    };
    let mut mesh = Mesh::default();
    const STEPS: u32 = 12;
    for j in 0..=STEPS {
        for i in 0..=STEPS {
            let (x, y) = (i as f32 / STEPS as f32, j as f32 / STEPS as f32);
            mesh.colored_vertex(r.min + r.size() * vec2(x, y), mesh_color(x, y));
            if i < STEPS && j < STEPS {
                let index = j * (STEPS + 1) + i;
                mesh.add_triangle(index, index + 1, index + STEPS + 1);
                mesh.add_triangle(index + 1, index + STEPS + 2, index + STEPS + 1);
            }
        }
    }
    p.add(egui::Shape::mesh(mesh));
    if is_light {
        p.rect_filled(nav, 0.0, Color32::from_rgba_unmultiplied(255, 255, 255, 165));
        p.rect_filled(inspector, 0.0, Color32::from_rgba_unmultiplied(255, 255, 255, 150));
        p.rect_filled(header, 0.0, Color32::from_rgba_unmultiplied(255, 255, 255, 190));
        let divider = Stroke::new(1.0, Color32::from_black_alpha(26));
        p.line_segment([header.left_bottom(), header.right_bottom()], divider);
        p.line_segment([nav.right_top(), nav.right_bottom()], divider);
        p.line_segment([inspector.left_top(), inspector.left_bottom()], divider);
    } else {
        p.rect_filled(nav, 0.0, Color32::from_white_alpha(5));
        p.rect_filled(inspector, 0.0, Color32::from_white_alpha(4));
        p.rect_filled(header, 0.0, Color32::from_black_alpha(120));
        let divider = Stroke::new(1.0, Color32::from_rgba_unmultiplied(245, 158, 11, 34));
        p.line_segment([header.left_bottom(), header.right_bottom()], divider);
        p.line_segment([nav.right_top(), nav.right_bottom()], divider);
        p.line_segment([inspector.left_top(), inspector.left_bottom()], divider);
    }
}

pub fn panel(p: &Painter, r: Rect, radius: u8) {
    let (fill, stroke) = if is_light() {
        (
            Color32::from_rgba_unmultiplied(255, 255, 255, 224),
            edge(),
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(28, 22, 17, 232),
            edge(),
        )
    };
    p.rect(r, radius, fill, Stroke::new(1.0, stroke), StrokeKind::Inside);
}

pub fn purple(p: &Painter, r: Rect, radius: u8, quiet: bool) {
    let (hi, lo) = current_accent().gradient();
    let (from, to) = if quiet {
        (
            [
                (hi[0] as f32 * 0.65) as u8,
                (hi[1] as f32 * 0.65) as u8,
                (hi[2] as f32 * 0.65) as u8,
            ],
            [
                (lo[0] as f32 * 0.65) as u8,
                (lo[1] as f32 * 0.65) as u8,
                (lo[2] as f32 * 0.65) as u8,
            ],
        )
    } else {
        (hi, lo)
    };
    p.rect_filled(r, radius, Color32::from_rgb(to[0], to[1], to[2]));
    let mut mesh = Mesh::default();
    let corner = radius as f32;
    for step in 0..=10 {
        let v = step as f32 / 10.0;
        let delta = (corner - (v * r.height()).min((1.0 - v) * r.height())).max(0.0);
        let inset = corner - (corner * corner - delta * delta).max(0.0).sqrt();
        let color =
            |channel: usize| (from[channel] as f32 * (1.0 - v) + to[channel] as f32 * v) as u8;
        let color = Color32::from_rgb(color(0), color(1), color(2));
        let y = r.top() + v * r.height();
        mesh.colored_vertex(pos2(r.left() + inset, y), color);
        mesh.colored_vertex(pos2(r.right() - inset, y), color);
        if step < 10 {
            let i = step * 2;
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i + 1, i + 3, i + 2);
        }
    }
    p.add(egui::Shape::mesh(mesh));
    p.rect_stroke(
        r,
        radius,
        Stroke::new(1.0, Color32::from_white_alpha(35)),
        StrokeKind::Inside,
    );
}

pub fn button(ui: &mut Ui, r: Rect, label: &str, symbol: Option<&str>, tone: Tone) -> Response {
    let response = ui.interact(
        r,
        ui.scope_id().with(("button", label, symbol)),
        Sense::click(),
    );
    let accessible = if label.is_empty() {
        match symbol.unwrap_or_default() {
            "win_minimize" => "Minimize",
            "win_maximize" => "Maximize",
            "win_restore" => "Restore",
            "win_close" => "Close Studio",
            "more_dots" => "Wallpaper options",
            "star_filled" => "Remove from Favorites",
            "star_outline" => "Add to Favorites",
            "play" => "Resume wallpaper",
            "pause" => "Pause wallpaper",
            "volume_high" => "Mute wallpaper",
            "volume_mute" => "Unmute wallpaper",
            _ => "",
        }
    } else {
        label
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, accessible));
    let p = ui.painter();
    let radius = if tone == Tone::Selected { 7 } else { 6 };
    match tone {
        Tone::Primary => purple(p, r, radius, false),
        Tone::Selected => purple(p, r, radius, true),
        Tone::Neutral => panel(p, r, radius),
        Tone::Bare => {}
    }
    if response.hovered() || response.has_focus() {
        p.rect_filled(r, radius, HOVER);
        if tone != Tone::Bare {
            p.rect_stroke(
                r,
                radius,
                Stroke::new(1.0, Color32::from_white_alpha(45)),
                StrokeKind::Inside,
            );
        }
    }
    let size = if tone == Tone::Selected { 15.0 } else { 13.5 };
    let icon_size = if label.is_empty() { 19.0 } else { 15.0 };
    if let Some(symbol) = symbol {
        let width = if label.is_empty() {
            icon_size
        } else {
            p.layout_no_wrap(label.to_string(), FontId::proportional(size), TEXT)
                .size()
                .x
                + icon_size
                + 7.0
        };
        let x = r.center().x - width / 2.0;
        icon(
            ui,
            Rect::from_center_size(
                pos2(x + icon_size / 2.0, r.center().y),
                Vec2::splat(icon_size),
            ),
            symbol,
        );
        if !label.is_empty() {
            text(
                p,
                pos2(x + icon_size + 7.0, r.center().y),
                Align2::LEFT_CENTER,
                label,
                size,
                TEXT,
            );
        }
    } else {
        text(p, r.center(), Align2::CENTER_CENTER, label, size, TEXT);
    }
    response
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Primary,
    Selected,
    Neutral,
    Bare,
}

pub fn navigation(ui: &mut Ui, r: Rect, label: &str, symbol: &str, active: bool) -> Response {
    let response = ui.interact(r, ui.scope_id().with(("navigation", label)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    if active {
        purple(ui.painter(), r, 7, true);
        let pill = Rect::from_min_size(pos2(r.left() + 3.0, r.top() + 8.0), vec2(3.5, r.height() - 16.0));
        ui.painter().rect_filled(pill, 2.0, Color32::from_rgb(254, 243, 199));
    }
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(r, 7, HOVER);
        if !active {
            ui.painter().rect_stroke(
                r,
                7,
                Stroke::new(1.0, Color32::from_white_alpha(28)),
                StrokeKind::Inside,
            );
        }
    }
    icon(
        ui,
        rect(r.left() + 12.0, r.center().y - 10.0, 20.0, 20.0),
        symbol,
    );
    text(
        ui.painter(),
        pos2(r.left() + 46.0, r.center().y),
        Align2::LEFT_CENTER,
        label,
        15.5,
        TEXT,
    );
    response
}

pub fn tag(ui: &mut Ui, at: Pos2, label: &str, size: f32) -> f32 {
    let width = ui
        .painter()
        .layout_no_wrap(label.into(), FontId::proportional(size), TEXT)
        .size()
        .x
        + 14.0;
    let r = rect(at.x, at.y, width, 21.0);
    panel(ui.painter(), r, 5);
    text(
        ui.painter(),
        r.center(),
        Align2::CENTER_CENTER,
        label,
        size,
        TEXT,
    );
    width + 6.0
}

pub fn active(p: &Painter, at: Pos2) {
    let r = rect(at.x, at.y, 59.0, 22.0);
    p.rect(
        r,
        6,
        Color32::from_rgb(6, 51, 42),
        Stroke::new(1.0, Color32::from_rgb(16, 112, 81)),
        StrokeKind::Inside,
    );
    p.circle_filled(
        pos2(r.left() + 11.0, r.center().y),
        3.2,
        Color32::from_rgb(53, 222, 138),
    );
    text(
        p,
        pos2(r.left() + 20.0, r.center().y),
        Align2::LEFT_CENTER,
        "Active",
        12.0,
        TEXT,
    );
}

pub fn toggle(ui: &mut Ui, r: Rect, key: &str, selected: bool) -> Response {
    let id = ui.scope_id().with(key);
    let response = ui.interact(r, id, Sense::click()).on_hover_text(key);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, selected, key));
    let animation = ui
        .ctx()
        .animate_bool_with_time(id.with("position"), selected, 0.16);
    let off = Color32::from_rgb(51, 65, 85);
    let fill = egui::lerp(
        egui::Rgba::from(off)..=egui::Rgba::from(accent_color()),
        animation,
    );
    ui.painter().rect_filled(r, 10, Color32::from(fill));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_stroke(
            r,
            10,
            Stroke::new(1.0, Color32::from_white_alpha(70)),
            StrokeKind::Inside,
        );
    }
    ui.painter().circle_filled(
        pos2(
            r.left() + 10.0 + (r.width() - 20.0) * animation,
            r.center().y,
        ),
        7.5,
        TEXT,
    );
    response
}

pub fn child(ui: &mut Ui, r: Rect, id: &str) -> Ui {
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(r)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(ui.clip_rect().intersect(r));
    child.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
    child
}

pub fn icon(ui: &Ui, r: Rect, name: &str) {
    let bytes: &'static [u8] = match name {
        "mark" => include_bytes!("../../../assets/brand/kinetik_mark.svg"),
        "library" => include_bytes!("../../../assets/icons/library.svg"),
        "shaders" => include_bytes!("../../../assets/icons/shaders.svg"),
        "gaming" => include_bytes!("../../../assets/icons/gaming.svg"),
        "audio" => include_bytes!("../../../assets/icons/audio.svg"),
        "displays" => include_bytes!("../../../assets/icons/displays.svg"),
        "settings" => include_bytes!("../../../assets/icons/settings.svg"),
        "play" => include_bytes!("../../../assets/icons/play.svg"),
        "pause" => include_bytes!("../../../assets/icons/pause.svg"),
        "volume_high" => include_bytes!("../../../assets/icons/volume_high.svg"),
        "volume_mute" => include_bytes!("../../../assets/icons/volume_mute.svg"),
        "plus" => include_bytes!("../../../assets/icons/plus.svg"),
        "search" => include_bytes!("../../../assets/icons/search.svg"),
        "star_outline" => include_bytes!("../../../assets/icons/star_outline.svg"),
        "star_filled" => include_bytes!("../../../assets/icons/star_filled.svg"),
        "more_dots" => include_bytes!("../../../assets/icons/more_dots.svg"),
        "folder_open" => include_bytes!("../../../assets/icons/folder_open.svg"),
        "trash" => include_bytes!("../../../assets/icons/trash.svg"),
        "check" => include_bytes!("../../../assets/icons/check.svg"),
        "chevron_down" => include_bytes!("../../../assets/icons/chevron_down.svg"),
        "win_minimize" => include_bytes!("../../../assets/icons/win_minimize.svg"),
        "win_maximize" => include_bytes!("../../../assets/icons/win_maximize.svg"),
        "win_restore" => include_bytes!("../../../assets/icons/win_restore.svg"),
        "win_close" => include_bytes!("../../../assets/icons/win_close.svg"),
        "battery" => include_bytes!("../../../assets/icons/battery.svg"),
        "bolt" => include_bytes!("../../../assets/icons/bolt.svg"),
        _ => return,
    };
    Image::from_bytes(format!("bytes://m7-{name}.svg"), bytes).paint_at(ui, r);
}

pub fn drag_region(ui: &mut Ui, r: Rect) {
    let drag = ui.interact(r, ui.scope_id().with("caption"), Sense::click_and_drag());
    if drag.double_clicked() {
        let maximized = ui
            .ctx()
            .input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
    } else if drag.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}
