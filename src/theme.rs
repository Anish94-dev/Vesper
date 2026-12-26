use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2,
};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub chrome: Color32,
    pub surface: Color32,
    pub surface_alt: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub active: Color32,
    pub border: Color32,
    pub border_soft: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    pub success: Color32,
    pub success_soft: Color32,
    pub private: Color32,
    pub private_soft: Color32,
    pub shadow: Color32,
    pub is_dark: bool,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            bg: Color32::from_rgb(10, 12, 22),
            chrome: Color32::from_rgb(15, 17, 30),
            surface: Color32::from_rgb(20, 23, 38),
            surface_alt: Color32::from_rgb(26, 30, 48),
            raised: Color32::from_rgb(31, 36, 56),
            hover: Color32::from_rgb(37, 43, 66),
            active: Color32::from_rgb(45, 52, 79),
            border: Color32::from_rgb(43, 49, 74),
            border_soft: Color32::from_rgb(32, 37, 57),
            text: Color32::from_rgb(243, 245, 251),
            muted: Color32::from_rgb(157, 164, 190),
            faint: Color32::from_rgb(108, 116, 145),
            accent: Color32::from_rgb(255, 120, 78),
            accent_hover: Color32::from_rgb(255, 143, 106),
            accent_soft: Color32::from_rgba_unmultiplied(255, 120, 78, 34),
            on_accent: Color32::from_rgb(26, 13, 7),
            danger: Color32::from_rgb(255, 100, 114),
            danger_soft: Color32::from_rgba_unmultiplied(255, 100, 114, 30),
            success: Color32::from_rgb(72, 213, 151),
            success_soft: Color32::from_rgba_unmultiplied(72, 213, 151, 28),
            private: Color32::from_rgb(195, 155, 255),
            private_soft: Color32::from_rgb(41, 32, 66),
            shadow: Color32::from_rgba_unmultiplied(0, 0, 0, 110),
            is_dark: true,
        }
    }

    pub fn light() -> Self {
        Self {
            bg: Color32::from_rgb(244, 241, 236),
            chrome: Color32::from_rgb(251, 249, 245),
            surface: Color32::from_rgb(255, 255, 255),
            surface_alt: Color32::from_rgb(247, 243, 237),
            raised: Color32::from_rgb(255, 255, 255),
            hover: Color32::from_rgb(238, 233, 225),
            active: Color32::from_rgb(229, 223, 214),
            border: Color32::from_rgb(224, 218, 208),
            border_soft: Color32::from_rgb(237, 232, 224),
            text: Color32::from_rgb(28, 25, 36),
            muted: Color32::from_rgb(106, 101, 118),
            faint: Color32::from_rgb(150, 144, 158),
            accent: Color32::from_rgb(231, 95, 51),
            accent_hover: Color32::from_rgb(214, 79, 36),
            accent_soft: Color32::from_rgba_unmultiplied(231, 95, 51, 26),
            on_accent: Color32::from_rgb(255, 255, 255),
            danger: Color32::from_rgb(210, 62, 76),
            danger_soft: Color32::from_rgba_unmultiplied(210, 62, 76, 22),
            success: Color32::from_rgb(28, 152, 101),
            success_soft: Color32::from_rgba_unmultiplied(28, 152, 101, 22),
            private: Color32::from_rgb(116, 74, 201),
            private_soft: Color32::from_rgb(239, 232, 250),
            shadow: Color32::from_rgba_unmultiplied(40, 30, 20, 46),
            is_dark: false,
        }
    }

    pub fn accent_or_private(&self, private: bool) -> Color32 {
        if private { self.private } else { self.accent }
    }

    pub fn accent_soft_or_private(&self, private: bool) -> Color32 {
        if private { self.private_soft } else { self.accent_soft }
    }
}

pub fn cr(radius: f32) -> CornerRadius {
    CornerRadius::same(radius.max(0.0).min(255.0).round() as u8)
}

pub fn ui_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn mono_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn bold_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("vesper-bold".into()))
}

/// Load the Segoe UI interface font.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut prop: Vec<String> = Vec::new();
    let mut bold_family: Vec<String> = Vec::new();

    {
        let windir = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:/Windows"));
        let dir = windir.join("Fonts");

        let load = |file: &str| -> Option<Arc<egui::FontData>> {
            let bytes = std::fs::read(dir.join(file)).ok()?;
            Some(Arc::new(egui::FontData::from_owned(bytes)))
        };

        let regular = ["segoeui.ttf", "segoeuib.ttf", "seguisb.ttf"]
            .iter()
            .find_map(|f| load(f));
        let bold = ["seguisb.ttf", "segoeuib.ttf", "segoeui.ttf"]
            .iter()
            .find_map(|f| load(f));

        if let Some(data) = regular {
            fonts.font_data.insert("vesper-ui".to_string(), data);
            prop.push("vesper-ui".to_string());
            bold_family.push("vesper-ui".to_string());
        }
        if let Some(data) = bold {
            fonts.font_data.insert("vesper-bold".to_string(), data);
            bold_family.insert(0, "vesper-bold".to_string());
        }
    }

    // Last resort: egui's bundled fonts (including its emoji font).
    let defaults = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for name in defaults {
        if !prop.contains(&name) {
            prop.push(name.clone());
        }
        if !bold_family.contains(&name) {
            bold_family.push(name);
        }
    }
    if bold_family.is_empty() {
        bold_family = prop.clone();
    }
    fonts.families.insert(FontFamily::Proportional, prop);
    fonts.families.insert(FontFamily::Name("vesper-bold".into()), bold_family);
    ctx.set_fonts(fonts);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Stop,
    Home,
    Shield,
    ShieldOff,
    ShieldCheck,
    Star,
    StarFilled,
    Download,
    More,
    Plus,
    Close,
    Minimize,
    Maximize,
    Restore,
    Lock,
    Globe,
    Search,
    Clock,
    Bookmark,
    Sliders,
    Trash,
    External,
    Info,
    Check,
    Sun,
    Moon,
    Private,
    Warning,
    Edit,
    Print,
    ChevronDown,
    ChevronRight,
    Grid,
    Folder,
    Heart,
}

fn p(rect: Rect, x: f32, y: f32) -> Pos2 {
    Pos2::new(
        rect.left() + x / 24.0 * rect.width(),
        rect.top() + y / 24.0 * rect.height(),
    )
}

fn star_points(rect: Rect) -> Vec<Pos2> {
    let center = rect.center();
    let r_outer = rect.width() * 0.44;
    let r_inner = r_outer * 0.45;
    (0..10)
        .map(|i| {
            let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
            let r = if i % 2 == 0 { r_outer } else { r_inner };
            Pos2::new(center.x + angle.cos() * r, center.y + angle.sin() * r)
        })
        .collect()
}

/// Paint a line icon inside `rect`.
pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32, width: f32) {
    let side = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let stroke = Stroke::new(width, color);
    let line = |pts: &[(f32, f32)]| {
        let points: Vec<Pos2> = pts.iter().map(|&(x, y)| p(r, x, y)).collect();
        if points.len() >= 2 {
            painter.add(Shape::line(points, stroke));
        }
    };
    let closed = |pts: &[(f32, f32)]| {
        let points: Vec<Pos2> = pts.iter().map(|&(x, y)| p(r, x, y)).collect();
        painter.add(Shape::closed_line(points, stroke));
    };
    let circle_center = |x: f32, y: f32| p(r, x, y);
    let radius = |v: f32| v / 24.0 * r.width();
    let dot = |x: f32, y: f32| painter.circle_filled(p(r, x, y), width * 0.95, color);

    match icon {
        Icon::Back => line(&[(15.0, 5.0), (8.0, 12.0), (15.0, 19.0)]),
        Icon::Forward => line(&[(9.0, 5.0), (16.0, 12.0), (9.0, 19.0)]),
        Icon::ChevronDown => line(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]),
        Icon::ChevronRight => line(&[(9.0, 5.0), (16.0, 12.0), (9.0, 19.0)]),
        Icon::Reload => {
            painter.circle_stroke(circle_center(12.0, 12.0), radius(7.2), stroke);
            painter.add(Shape::convex_polygon(
                vec![p(r, 17.3, 3.4), p(r, 18.6, 8.8), p(r, 13.2, 8.0)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Stop => {
            closed(&[(7.0, 7.0), (17.0, 7.0), (17.0, 17.0), (7.0, 17.0)]);
        }
        Icon::Close => {
            line(&[(6.5, 6.5), (17.5, 17.5)]);
            line(&[(17.5, 6.5), (6.5, 17.5)]);
        }
        Icon::Plus => {
            line(&[(12.0, 5.0), (12.0, 19.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Minimize => line(&[(6.0, 12.0), (18.0, 12.0)]),
        Icon::Maximize => closed(&[(6.0, 6.0), (18.0, 6.0), (18.0, 18.0), (6.0, 18.0)]),
        Icon::Restore => {
            closed(&[(6.0, 9.0), (15.0, 9.0), (15.0, 18.0), (6.0, 18.0)]);
            line(&[(9.0, 9.0), (9.0, 6.0), (18.0, 6.0), (18.0, 15.0), (15.0, 15.0)]);
        }
        Icon::Home => {
            line(&[(4.0, 11.5), (12.0, 4.5), (20.0, 11.5)]);
            line(&[(6.5, 10.5), (6.5, 19.5), (17.5, 19.5), (17.5, 10.5)]);
            line(&[(10.0, 19.5), (10.0, 14.0), (14.0, 14.0), (14.0, 19.5)]);
        }
        Icon::More => {
            dot(12.0, 5.5);
            dot(12.0, 12.0);
            dot(12.0, 18.5);
        }
        Icon::Search => {
            painter.circle_stroke(circle_center(10.5, 10.5), radius(5.7), stroke);
            line(&[(15.0, 15.0), (19.5, 19.5)]);
        }
        Icon::Clock => {
            painter.circle_stroke(circle_center(12.0, 12.0), radius(8.2), stroke);
            line(&[(12.0, 7.2), (12.0, 12.0), (15.8, 14.2)]);
        }
        Icon::Lock => {
            painter.rect_stroke(
                Rect::from_min_max(p(r, 5.5, 10.5), p(r, 18.5, 20.0)),
                cr(radius(2.0)),
                stroke,
                StrokeKind::Middle,
            );
            line(&[(8.0, 10.5), (8.0, 8.0)]);
            line(&[(8.0, 8.0), (9.0, 6.0), (12.0, 5.0), (15.0, 6.0), (16.0, 8.0), (16.0, 10.5)]);
            dot(12.0, 15.0);
        }
        Icon::Globe => {
            painter.circle_stroke(circle_center(12.0, 12.0), radius(8.4), stroke);
            line(&[(3.8, 12.0), (20.2, 12.0)]);
            line(&[(12.0, 3.6), (9.0, 8.0), (8.0, 12.0), (9.0, 16.0), (12.0, 20.4)]);
            line(&[(12.0, 3.6), (15.0, 8.0), (16.0, 12.0), (15.0, 16.0), (12.0, 20.4)]);
        }
        Icon::Shield | Icon::ShieldOff | Icon::ShieldCheck => {
            let pts = [(12.0, 3.0), (19.5, 5.8), (19.5, 11.5), (18.2, 16.0), (15.4, 19.0), (12.0, 21.5), (8.6, 19.0), (5.8, 16.0), (4.5, 11.5), (4.5, 5.8)];
            closed(&pts);
            if icon == Icon::ShieldCheck {
                line(&[(8.5, 12.0), (11.0, 14.6), (15.8, 9.4)]);
            }
            if icon == Icon::ShieldOff {
                line(&[(5.0, 4.5), (19.0, 19.5)]);
            }
        }
        Icon::Star | Icon::StarFilled => {
            let pts = star_points(r);
            if icon == Icon::StarFilled {
                painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
            } else {
                painter.add(Shape::closed_line(pts, stroke));
            }
        }
        Icon::Download => {
            line(&[(12.0, 4.0), (12.0, 15.0)]);
            line(&[(7.5, 10.8), (12.0, 15.2), (16.5, 10.8)]);
            line(&[(4.5, 15.5), (4.5, 19.5), (19.5, 19.5), (19.5, 15.5)]);
        }
        Icon::Bookmark => {
            closed(&[(7.0, 4.0), (17.0, 4.0), (17.0, 20.0), (12.0, 16.0), (7.0, 20.0)]);
        }
        Icon::Sliders => {
            line(&[(4.0, 7.0), (20.0, 7.0)]);
            line(&[(4.0, 12.0), (20.0, 12.0)]);
            line(&[(4.0, 17.0), (20.0, 17.0)]);
            painter.circle_filled(p(r, 9.0, 7.0), radius(2.2), color);
            painter.circle_filled(p(r, 15.5, 12.0), radius(2.2), color);
            painter.circle_filled(p(r, 8.0, 17.0), radius(2.2), color);
        }
        Icon::Trash => {
            line(&[(4.5, 7.0), (19.5, 7.0)]);
            line(&[(9.0, 7.0), (9.5, 4.0), (14.5, 4.0), (15.0, 7.0)]);
            line(&[(6.5, 7.0), (7.5, 20.0), (16.5, 20.0), (17.5, 7.0)]);
            line(&[(10.2, 10.5), (10.5, 16.5)]);
            line(&[(13.8, 10.5), (13.5, 16.5)]);
        }
        Icon::External => {
            line(&[(13.5, 5.0), (19.0, 5.0), (19.0, 10.5)]);
            line(&[(19.0, 5.0), (11.0, 13.0)]);
            line(&[(10.0, 6.0), (5.0, 6.0), (5.0, 19.0), (18.0, 19.0), (18.0, 14.0)]);
        }
        Icon::Info => {
            painter.circle_stroke(circle_center(12.0, 12.0), radius(8.5), stroke);
            dot(12.0, 8.0);
            line(&[(12.0, 11.5), (12.0, 17.0)]);
        }
        Icon::Check => line(&[(5.5, 12.5), (10.0, 17.0), (18.5, 7.5)]),
        Icon::Sun => {
            painter.circle_stroke(circle_center(12.0, 12.0), radius(4.2), stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::PI / 4.0;
                let (s, c) = a.sin_cos();
                line(&[(12.0 + 7.0 * c, 12.0 + 7.0 * s), (12.0 + 9.3 * c, 12.0 + 9.3 * s)]);
            }
        }
        Icon::Moon => {
            line(&[(15.5, 4.0), (12.0, 5.2), (8.0, 7.8), (6.0, 12.0), (7.0, 16.0), (10.5, 19.0), (15.0, 19.5), (18.5, 17.0)]);
            line(&[(15.5, 4.0), (14.0, 8.0), (15.0, 12.0), (18.0, 14.5), (18.5, 17.0)]);
        }
        Icon::Private => {
            line(&[(3.5, 12.5), (6.0, 7.5), (10.0, 5.0), (14.0, 5.0), (18.0, 7.5), (20.5, 12.5)]);
            line(&[(4.0, 12.5), (20.0, 12.5)]);
            painter.circle_stroke(circle_center(8.0, 16.0), radius(2.8), stroke);
            painter.circle_stroke(circle_center(16.0, 16.0), radius(2.8), stroke);
            line(&[(10.8, 16.0), (13.2, 16.0)]);
        }
        Icon::Warning => {
            closed(&[(12.0, 4.0), (21.0, 19.5), (3.0, 19.5)]);
            line(&[(12.0, 9.5), (12.0, 14.5)]);
            dot(12.0, 17.0);
        }
        Icon::Edit => {
            line(&[(5.0, 19.0), (6.0, 15.0), (15.5, 5.5), (18.5, 8.5), (9.0, 18.0), (5.0, 19.0)]);
            line(&[(13.5, 7.5), (16.5, 10.5)]);
        }
        Icon::Print => {
            closed(&[(7.0, 8.0), (7.0, 4.0), (17.0, 4.0), (17.0, 8.0)]);
            closed(&[(4.0, 8.0), (20.0, 8.0), (20.0, 16.0), (17.0, 16.0), (17.0, 13.0), (7.0, 13.0), (7.0, 16.0), (4.0, 16.0)]);
            closed(&[(7.0, 15.0), (17.0, 15.0), (17.0, 20.0), (7.0, 20.0)]);
        }
        Icon::Grid => {
            for (x, y) in [(4.5, 4.5), (13.0, 4.5), (4.5, 13.0), (13.0, 13.0)] {
                painter.rect_stroke(
                    Rect::from_min_max(p(r, x, y), p(r, x + 6.5, y + 6.5)),
                    cr(radius(1.5)),
                    stroke,
                    StrokeKind::Middle,
                );
            }
        }
        Icon::Folder => {
            closed(&[(3.5, 6.5), (9.0, 6.5), (11.0, 9.0), (20.5, 9.0), (20.5, 18.5), (3.5, 18.5)]);
        }
        Icon::Heart => {
            painter.circle_stroke(circle_center(12.0, 12.0), radius(8.0), stroke);
            line(&[(8.2, 12.0), (10.8, 14.6), (15.8, 9.4)]);
        }
    }
}

/// The bundled Vesper logo, 256x256 straight-alpha RGBA (circular crop).
const LOGO_SIZE: usize = 256;
const LOGO_RGBA: &[u8] = include_bytes!("../assets/logo.rgba");

fn logo_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::new("vesper-logo-texture");
    if let Some(handle) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return handle;
    }
    let pixels = LOGO_RGBA
        .chunks_exact(4)
        .map(|px| Color32::from_rgba_unmultiplied(px[0], px[1], px[2], px[3]))
        .collect();
    let handle = ctx.load_texture(
        "vesper-logo",
        egui::ColorImage::new([LOGO_SIZE, LOGO_SIZE], pixels),
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| d.insert_temp(id, handle.clone()));
    handle
}

/// Draw the Vesper mark from the bundled logo artwork.
pub fn paint_logo(painter: &egui::Painter, rect: Rect) {
    let tex = logo_texture(painter.ctx());
    let side = rect.width().min(rect.height());
    let dest = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
    painter.image(tex.id(), dest, uv, Color32::WHITE);
}

/// Build an application icon for the taskbar and window switcher from the logo.
pub fn window_icon() -> egui::IconData {
    const SIZE: usize = 64;
    const FACTOR: usize = LOGO_SIZE / SIZE;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (mut r, mut g, mut b, mut a) = (0u32, 0u32, 0u32, 0u32);
            for sy in y * FACTOR..(y + 1) * FACTOR {
                for sx in x * FACTOR..(x + 1) * FACTOR {
                    let i = (sy * LOGO_SIZE + sx) * 4;
                    let pa = LOGO_RGBA[i + 3] as u32;
                    r += LOGO_RGBA[i] as u32 * pa;
                    g += LOGO_RGBA[i + 1] as u32 * pa;
                    b += LOGO_RGBA[i + 2] as u32 * pa;
                    a += pa;
                }
            }
            let o = (y * SIZE + x) * 4;
            if a > 0 {
                rgba[o] = (r / a) as u8;
                rgba[o + 1] = (g / a) as u8;
                rgba[o + 2] = (b / a) as u8;
            }
            rgba[o + 3] = (a / (FACTOR * FACTOR) as u32) as u8;
        }
    }
    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}

/// A clickable icon drawn in a fixed rectangle.
pub fn icon_button(
    ui: &Ui,
    rect: Rect,
    icon: Icon,
    pal: &Palette,
    enabled: bool,
    id_salt: &str,
) -> Response {
    let resp = ui.interact(rect, ui.id().with(id_salt), Sense::click());
    let hovered = resp.hovered() && enabled;
    let color = if !enabled {
        pal.faint
    } else if hovered {
        pal.text
    } else {
        pal.muted
    };
    if hovered {
        ui.painter().rect_filled(rect, cr(rect.height() * 0.3), pal.hover);
    }
    if resp.is_pointer_button_down_on() && enabled {
        ui.painter().rect_filled(rect, cr(rect.height() * 0.3), pal.active);
    }
    let side = (rect.width().min(rect.height()) * 0.5).clamp(14.0, 21.0);
    paint_icon(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(side)),
        icon,
        color,
        1.8,
    );
    resp
}

/// A filled accent button. Returns true when clicked.
pub fn primary_button(ui: &Ui, rect: Rect, label: &str, icon: Option<Icon>, pal: &Palette, id_salt: &str) -> bool {
    let resp = ui.interact(rect, ui.id().with(id_salt), Sense::click());
    let hovered = resp.hovered();
    let bg = if hovered { pal.accent_hover } else { pal.accent };
    ui.painter().rect_filled(rect, cr(8.0), bg);
    let font = ui_font(13.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, pal.on_accent);
    let total_w = galley.size().x + if icon.is_some() { 22.0 } else { 0.0 };
    let start_x = rect.center().x - total_w / 2.0;
    if let Some(icon) = icon {
        let icon_rect = Rect::from_center_size(
            Pos2::new(start_x + 8.0, rect.center().y),
            Vec2::splat(16.0),
        );
        paint_icon(ui.painter(), icon_rect, icon, pal.on_accent, 1.9);
    }
    ui.painter().galley(
        Pos2::new(start_x + if icon.is_some() { 22.0 } else { 0.0 }, rect.center().y - galley.size().y / 2.0),
        galley,
        pal.on_accent,
    );
    resp.clicked()
}

/// A subtle outlined button. Returns true when clicked.
pub fn ghost_button(ui: &Ui, rect: Rect, label: &str, icon: Option<Icon>, pal: &Palette, id_salt: &str) -> bool {
    let resp = ui.interact(rect, ui.id().with(id_salt), Sense::click());
    let hovered = resp.hovered();
    let bg = if hovered { pal.hover } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, cr(8.0), bg);
    ui.painter().rect_stroke(rect, cr(8.0), Stroke::new(1.0, pal.border), StrokeKind::Inside);
    let color = if hovered { pal.text } else { pal.muted };
    let font = ui_font(13.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, color);
    let total_w = galley.size().x + if icon.is_some() { 21.0 } else { 0.0 };
    let start_x = rect.center().x - total_w / 2.0;
    if let Some(icon) = icon {
        let icon_rect = Rect::from_center_size(Pos2::new(start_x + 7.5, rect.center().y), Vec2::splat(15.0));
        paint_icon(ui.painter(), icon_rect, icon, color, 1.8);
    }
    ui.painter().galley(
        Pos2::new(start_x + if icon.is_some() { 21.0 } else { 0.0 }, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    resp.clicked()
}

/// Draw text clipped to a rectangle, with an ellipsis when it does not fit.
pub fn paint_text_clipped(
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    font: FontId,
    color: Color32,
    align: Align2,
) {
    let mut galley = painter.layout_no_wrap(text.to_string(), font.clone(), color);
    if galley.size().x > rect.width() {
        // Binary search for the longest prefix that fits with an ellipsis.
        let chars: Vec<char> = text.chars().collect();
        let mut lo = 0usize;
        let mut hi = chars.len();
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let mut candidate: String = chars[..mid].iter().collect();
            candidate.push('…');
            let trial = painter.layout_no_wrap(candidate, font.clone(), color);
            if trial.size().x <= rect.width() {
                galley = trial;
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        if lo == 0 {
            galley = painter.layout_no_wrap("…".to_string(), font.clone(), color);
        }
    }
    let pos = align.align_size_within_rect(galley.size(), rect).left_top();
    painter.galley(pos, galley, color);
}

/// A small colored tile with the first letter of the site. Used as a favicon.
pub fn paint_site_tile(painter: &egui::Painter, rect: Rect, url: &str, pal: &Palette, private: bool) {
    let host = crate::config::pretty_host(url);
    let letter = host
        .chars()
        .find(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase().to_string())
        .unwrap_or_else(|| "•".to_string());
    let hash = host.bytes().fold(7u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
    let palette: [(u8, u8, u8); 6] = [
        (255, 120, 78),
        (96, 165, 250),
        (72, 203, 151),
        (195, 155, 255),
        (244, 114, 182),
        (250, 190, 80),
    ];
    let (r, g, b) = palette[(hash as usize) % palette.len()];
    let fill = if private {
        pal.private
    } else {
        Color32::from_rgb(r, g, b)
    };
    painter.rect_filled(rect, cr(rect.width() * 0.26), fill);
    let color = if private || pal.is_dark {
        Color32::from_rgb(18, 18, 26)
    } else {
        Color32::WHITE
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        bold_font(rect.height() * 0.5),
        color,
    );
}

/// Glowing loading bar in the browser accent color (orange for normal windows)
/// that grows with real page load progress.
/// `track` is the full-width strip the bar runs along, `progress` (0..1) sets
/// how far the bar reaches, `time` drives the bright highlight sweeping along
/// the filled part, `alpha` fades the bar in and out, and `color` is the accent.
pub fn paint_loading_bar(painter: &egui::Painter, track: Rect, progress: f32, time: f32, alpha: f32, color: Color32) {
    let p = progress.clamp(0.0, 1.0);
    if alpha <= 0.001 || p <= 0.0 || track.width() <= 1.0 || track.height() <= 0.0 {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    let a8 = |base: f32| (base * a).round().clamp(0.0, 255.0) as u8;
    let accent = |base: f32| {
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a8(base))
    };

    let radius = track.height() * 0.5;
    // Always show at least a small rounded stub, even at the very start.
    let end = track.left() + (track.width() * p).max(track.height());
    let tip = (end - radius).max(track.left());
    let fill = Rect::from_min_max(
        Pos2::new(track.left(), track.top()),
        Pos2::new(tip.max(track.left() + 0.5), track.bottom()),
    );
    let center_y = track.center().y;
    let tip_pos = Pos2::new(tip, center_y);

    // Soft glow layers of the accent color behind the filled part.
    for (spread, base_alpha) in [(7.0, 14.0), (4.0, 28.0), (1.8, 56.0)] {
        let glow = Rect::from_min_max(
            Pos2::new(track.left(), track.top() - spread),
            Pos2::new(end, track.bottom() + spread),
        );
        painter.rect_filled(glow, radius + spread, accent(base_alpha));
    }

    // Solid accent bar with a rounded leading edge.
    painter.rect_filled(fill, radius, accent(242.0));
    painter.circle_filled(tip_pos, radius, accent(242.0));

    // Bright highlight sweeping along the filled part while the page loads.
    let w = (end - track.left()).max(1.0);
    let band = (w * 0.55).clamp(48.0, 260.0);
    let travel = w + band;
    let x = track.left() - band + (time / 1.25).rem_euclid(1.0) * travel;
    let y0 = track.top() - 1.6;
    let y1 = track.bottom() + 1.6;
    let white = |al: f32| Color32::from_rgba_unmultiplied(255, 255, 255, a8(al));
    use egui::epaint::Mesh;
    let mut sweep = Mesh::default();
    sweep.colored_vertex(Pos2::new(x, y0), white(0.0));
    sweep.colored_vertex(Pos2::new(x, y1), white(0.0));
    sweep.colored_vertex(Pos2::new(x + band * 0.5, y0), white(150.0));
    sweep.colored_vertex(Pos2::new(x + band * 0.5, y1), white(150.0));
    sweep.colored_vertex(Pos2::new(x + band, y0), white(0.0));
    sweep.colored_vertex(Pos2::new(x + band, y1), white(0.0));
    sweep.add_triangle(0, 1, 2);
    sweep.add_triangle(1, 3, 2);
    sweep.add_triangle(2, 3, 4);
    sweep.add_triangle(3, 5, 4);
    let clip = Rect::from_min_max(
        Pos2::new(track.left(), y0 - 1.0),
        Pos2::new(end, y1 + 1.0),
    );
    painter.with_clip_rect(painter.clip_rect().intersect(clip)).add(sweep);
}

/// Soft shadow under an overlay card.
pub fn paint_shadow(painter: &egui::Painter, rect: Rect, radius: f32, color: Color32) {
    for i in 1..=5 {
        let spread = i as f32 * 2.0;
        let alpha = color.a() as f32 * (0.11 - i as f32 * 0.015);
        let c = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha.max(0.0) as u8);
        painter.rect_filled(rect.expand(spread).translate(Vec2::new(0.0, 1.5)), cr(radius + spread), c);
    }
}

/// A simple section heading for internal pages.
pub fn section_label(ui: &mut Ui, title: &str, pal: &Palette) {
    ui.add_space(2.0);
    ui.label(egui::RichText::new(title.to_uppercase()).font(ui_font(11.0)).color(pal.faint));
}
