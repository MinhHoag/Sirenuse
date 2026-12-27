use super::*;
use egui::{Align2, FontId, Rect, Sense, Ui, pos2, vec2};

pub const PAGE_ISLAND: usize = 0;
pub const PAGE_MINI: usize = 1;
pub const PAGE_FULLSCREEN: usize = 2;
pub const PAGE_STYLES: usize = 3;
pub const PAGE_TEXT: usize = 4;
pub const PAGE_EFFECTS: usize = 5;
pub const PAGE_LYRICS: usize = 6;
pub const PAGE_SOURCES: usize = 7;
pub const PAGE_GENERAL: usize = 8;
pub const PAGE_ADVANCED: usize = 9;
pub const PAGE_SHORTCUTS: usize = 10;

pub const PAGES: [(&str, &str, &str); 11] = [
    (
        "Island",
        "Island",
        "Position, shape, lyrics, size and behavior for the Dynamic Island.",
    ),
    (
        "Mini player",
        "Mini player",
        "Window behavior, artwork style and lyrics for the compact mini player.",
    ),
    (
        "Full screen",
        "Full screen",
        "Stage layout, text size, line spacing and singers for full screen.",
    ),
    (
        "Styles",
        "Styles",
        "Shared presets, theme, accent color and background across players.",
    ),
    (
        "Text",
        "Text",
        "Shared font, alignment, weight, color and second line across players.",
    ),
    (
        "Effects",
        "Effects",
        "Line transitions for full screen and mini player, and word effects.",
    ),
    (
        "Lyrics",
        "Lyrics",
        "Adjust timing, reload lyrics or open a local lyrics file.",
    ),
    (
        "Sources",
        "Lyric sources",
        "Choose where to look and which timing quality to prefer.",
    ),
    (
        "General",
        "General",
        "Manage startup, active media sources, music apps and updates.",
    ),
    (
        "Advanced",
        "Advanced",
        "Adjust frame rate, power mode and browser timing port.",
    ),
    (
        "Shortcuts",
        "Shortcuts",
        "Choose whether Sirenuse uses hotkeys and rebind every shortcut.",
    ),
];

fn palette(ui: &Ui) -> Palette {
    Palette::new(ui.visuals().dark_mode)
}
fn selection_blue(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(94, 154, 184)
    } else {
        Color32::from_rgb(36, 85, 115)
    }
}

fn selection_fill(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(32, 41, 45)
    } else {
        Color32::from_rgb(222, 230, 234)
    }
}

pub fn group(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) {
    let p = palette(ui);
    ui.add_space(10.);
    ui.label(RichText::new(title).strong().size(13.).color(p.muted));
    ui.add_space(2.);
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(12)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

fn tile(ui: &mut Ui, width: f32, height: f32, label: &str, selected: bool) -> (Rect, bool) {
    let p = palette(ui);
    let (r, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    let fill = if selected {
        selection_fill(ui)
    } else if response.hovered() {
        p.border
    } else {
        p.selection
    };
    ui.painter().rect(
        r,
        9.,
        fill,
        Stroke::new(
            1.0_f32,
            if selected || response.has_focus() {
                selection_blue(ui)
            } else {
                p.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        r.center_bottom() - vec2(0., 15.),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.),
        p.ink,
    );
    (r, response.clicked())
}

pub fn nav(ui: &mut Ui, index: usize, label: &str, selected: bool) -> bool {
    let p = palette(ui);
    let item_h = ((ui.max_rect().height() - 56.) / PAGES.len() as f32).clamp(31., 46.);
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), item_h), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label)
    });
    let painter = ui.painter();
    if selected || response.hovered() || response.has_focus() {
        painter.rect_filled(r, 9., if selected { p.selection } else { p.card });
    }
    if selected {
        painter.rect_filled(
            Rect::from_center_size(r.left_center(), vec2(3., 16.)),
            2.,
            p.ink,
        );
    }
    let color = if selected || response.hovered() {
        p.ink
    } else {
        p.muted
    };
    let c = pos2(r.center().x, r.top() + item_h * 0.36);
    let stroke = Stroke::new(1.45_f32, color);
    let line = |x, y, u, v| {
        painter.line_segment([c + vec2(x, y), c + vec2(u, v)], stroke);
    };
    match index {
        PAGE_ISLAND => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(20., 10.)),
                5.,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.circle_filled(c - vec2(4., 0.), 1.8, color);
        }
        PAGE_MINI => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(18., 13.)),
                3.,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_filled(
                Rect::from_center_size(c + vec2(-4., 0.), vec2(5., 7.)),
                1.5,
                color,
            );
            line(1., -2., 6., -2.);
            line(1., 2., 5., 2.);
        }
        PAGE_FULLSCREEN => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(20., 13.)),
                3.,
                stroke,
                egui::StrokeKind::Inside,
            );
            line(-3., -6., -3., 6.);
            line(1., -2., 6., -2.);
            line(1., 2., 5., 2.);
        }
        PAGE_STYLES => {
            painter.circle_stroke(c - vec2(3., 1.), 5.5, stroke);
            painter.circle_stroke(c + vec2(3., 1.), 5.5, stroke);
        }
        PAGE_TEXT => {
            line(-7., -6., 7., -6.);
            line(0., -6., 0., 6.);
            line(-3.5, 6., 3.5, 6.);
            line(-7., -6., -7., -3.);
            line(7., -6., 7., -3.);
        }
        PAGE_EFFECTS => {
            for (i, h) in [2.5, 5.5, 8., 4., 2.].into_iter().enumerate() {
                let x = i as f32 * 3.8 - 7.6;
                line(x, -h, x, h);
            }
        }
        PAGE_LYRICS => {
            for y in [-5., -1., 3.] {
                line(-8., y, -1., y);
            }
            line(4., 4., 4., -4.5);
            line(4., -4.5, 9., -5.5);
            painter.circle_filled(c + vec2(1.5, 4.), 2.6, color);
        }
        PAGE_SOURCES => {
            for y in [-5., 0., 5.] {
                painter.circle_stroke(c + vec2(-6.5, y), 1., stroke);
                line(-2., y, 7.5, y);
            }
        }
        PAGE_GENERAL => {
            painter.rect_stroke(
                Rect::from_center_size(c - vec2(0., 1.5), vec2(18., 12.)),
                2.5,
                stroke,
                egui::StrokeKind::Inside,
            );
            line(0., 4.5, 0., 7.);
            line(-4.5, 7., 4.5, 7.);
        }
        PAGE_SHORTCUTS => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(20., 12.)),
                2.5,
                stroke,
                egui::StrokeKind::Inside,
            );
            for (x, y) in [(-5., -2.5), (0., -2.5), (5., -2.5)] {
                painter.circle_filled(c + vec2(x, y), 1.1, color);
            }
            line(-5., 2.5, 5., 2.5);
        }
        _ => {
            for (x, y) in [(-4., -5.), (4., 0.), (-2., 5.)] {
                line(-8., y, 8., y);
                painter.circle_filled(c + vec2(x, y), 2.3, color);
            }
        }
    }
    painter.text(
        pos2(r.center().x, r.bottom() - 9.),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(11.5),
        color,
    );
    response.clicked()
}

pub fn switch(ui: &mut Ui, value: &mut bool, label: &str) -> bool {
    let p = palette(ui);
    let (r, mut response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *value, label)
    });
    let track = Rect::from_center_size(r.right_center() - vec2(19., 0.), vec2(38., 22.));
    let t = ui.ctx().animate_bool(response.id, *value);
    let fill = Color32::from_gray(if p.dark { 87 } else { 142 }).lerp_to_gamma(selection_blue(ui), t);
    ui.painter().rect_filled(track, 11., fill);
    if response.hovered() || response.has_focus() {
        ui.painter().rect_stroke(
            track.expand(2.),
            13.,
            Stroke::new(1.0_f32, p.muted),
            egui::StrokeKind::Outside,
        );
    }
    ui.painter().circle_filled(
        track.left_center() + vec2(11. + 16. * t, 0.),
        8.5,
        Color32::WHITE,
    );
    ui.painter().text(
        r.left_center(),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.),
        p.ink,
    );
    response.changed()
}

pub fn choice<T: Copy + PartialEq>(ui: &mut Ui, label: &str, value: &mut T, choices: &[(T, &str)]) {
    ui.label(label);
    let w = (ui.available_width() - 4. * (choices.len() - 1) as f32) / choices.len() as f32;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        for &(v, text) in choices {
            if ui
                .add_sized(
                    [w, 30.],
                    egui::Button::new(text)
                        .corner_radius(8.)
                        .stroke(Stroke::new(
                            1.0_f32,
                            if *value == v {
                                selection_blue(ui)
                            } else {
                                palette(ui).border
                            },
                        ))
                        .fill(if *value == v {
                            selection_fill(ui)
                        } else {
                            palette(ui).surface
                        }),
                )
                .clicked()
            {
                *value = v;
            }
        }
    });
}

pub fn language(ui: &mut Ui, code: &mut String) {
    const LANGS: &[(&str, &str)] = &[
        ("ar", "Arabic"),
        ("zh", "Chinese"),
        ("nl", "Dutch"),
        ("en", "English"),
        ("fr", "French"),
        ("de", "German"),
        ("hi", "Hindi"),
        ("id", "Indonesian"),
        ("it", "Italian"),
        ("ja", "Japanese"),
        ("ko", "Korean"),
        ("pl", "Polish"),
        ("pt", "Portuguese"),
        ("ru", "Russian"),
        ("es", "Spanish"),
        ("th", "Thai"),
        ("tr", "Turkish"),
        ("vi", "Vietnamese"),
    ];
    let selected = LANGS
        .iter()
        .find(|(id, _)| *id == code)
        .map_or(code.as_str(), |(_, name)| *name)
        .to_owned();
    ui.horizontal(|ui| {
        ui.label("Translate to");
        egui::ComboBox::from_id_salt("language")
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for &(id, name) in LANGS {
                    ui.selectable_value(code, id.to_owned(), name);
                }
            });
    });
}

pub fn provider(
    ui: &mut Ui,
    i: usize,
    count: usize,
    id: &str,
    enabled: &mut bool,
) -> Option<isize> {
    let (name, info) = match id {
        "paxsenix" => ("Apple Music", "Lyrics and timing from Paxsenix"),
        "lyricsplus" => ("LyricsPlus", "Apple Music lyrics and timing"),
        "amll" => ("AMLL", "Word timing for Apple Music songs"),
        "musixmatch" => ("Musixmatch", "Line and word timing"),
        "lrclib" => ("LRCLIB", "Community lyrics and line timing"),
        "unison" => ("Unison", "Community lyrics with timing"),
        "netease" => ("NetEase", "Line and word timing"),
        _ => (id, ""),
    };
    let mut movement = None;
    egui::Frame::new()
        .fill(palette(ui).surface)
        .inner_margin(8)
        .corner_radius(9)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("{:02}", i + 1));
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width() - 135., 38.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 1.;
                        ui.strong(name);
                        ui.weak(info);
                    },
                );
                for (dir, ok, arrow) in [(-1, i > 0, "↑"), (1, i + 1 < count, "↓")] {
                    if ui
                        .add_enabled(ok, egui::Button::new(arrow))
                        .on_hover_text(if dir < 0 { "Move up" } else { "Move down" })
                        .clicked()
                    {
                        movement = Some(dir);
                    }
                }
                switch(ui, enabled, "");
            });
        });
    movement
}

fn island(p: &egui::Painter, r: Rect, attached: bool, radius: f32, color: Color32) {
    let mut corners = egui::CornerRadius::same(radius as u8);
    if attached {
        corners.nw = 0;
        corners.ne = 0;
        // The shoulders curve out toward the screen edge.
        let size = (r.height() * 0.36).min(12.);
        for (origin, sign) in [(r.left_top(), -1.), (r.right_top(), 1.)] {
            for i in 0..size.ceil() as usize {
                let y = i as f32;
                let w = size - (size * size - (size - y).powi(2)).sqrt();
                p.rect_filled(
                    Rect::from_two_pos(origin + vec2(0., y), origin + vec2(sign * w, y + 1.)),
                    0.,
                    color,
                );
            }
        }
    }
    p.rect_filled(r, corners, color);
}

pub fn shapes(ui: &mut Ui, attached: &mut bool) {
    let w = (ui.available_width() - ui.spacing().item_spacing.x) / 2.;
    ui.horizontal(|ui| {
        for (value, label) in [(true, "Attached notch"), (false, "Rounded pill")] {
            let (tile, clicked) = tile(ui, w, 69., label, *attached == value);
            let r = Rect::from_center_size(tile.center_top() + vec2(0., 23.), vec2(90., 23.));
            island(ui.painter(), r, value, 12., Color32::BLACK);
            if clicked {
                *attached = value;
            }
        }
    });
}

pub fn animation_choices(ui: &mut Ui, chosen: &mut WordAnimation) {
    use WordAnimation::*;
    let w = (ui.available_width() - 2. * ui.spacing().item_spacing.x) / 3.;
    for row in [
        [(Fill, "Fill"), (Glow, "Glow"), (Pop, "Pop")],
        [(Rise, "Rise"), (Wave, "Wave"), (Karaoke, "Karaoke")],
        [
            (Focus, "Focus"),
            (Bounce, "Bounce"),
            (Typewriter, "Typewriter"),
        ],
    ] {
        ui.horizontal(|ui| {
            for (mode, name) in row {
                let (r, clicked) = tile(ui, w, 64., name, *chosen == mode);
                if clicked {
                    *chosen = mode;
                }
                let c = r.center_top() + vec2(0., 21.);
                let ink = if *chosen == mode {
                    selection_blue(ui)
                } else {
                    palette(ui).ink
                };
                let p = ui.painter();
                for i in -1i32..=1 {
                    let dy = match mode {
                        Rise => -4. * i as f32,
                        Wave => 4. * i as f32,
                        Bounce if i == 0 => -6.,
                        _ => 0.,
                    };
                    let center = c + vec2(i as f32 * 18., dy);
                    let size = match mode {
                        Pop if i == 0 => vec2(19., 10.),
                        Typewriter => vec2(5., 12.),
                        _ => vec2(13., 6.),
                    };
                    if mode == Glow && i == 0 {
                        p.circle_filled(center, 11., ink.gamma_multiply(0.2));
                    }
                    let alpha = match mode {
                        Focus if i != 0 => 0.2,
                        Fill | Karaoke if i < 0 => 1.,
                        _ if i != 0 => 0.5,
                        _ => 1.,
                    };
                    p.rect_filled(
                        Rect::from_center_size(center, size),
                        3.,
                        ink.gamma_multiply(alpha),
                    );
                }
                if mode == Karaoke {
                    p.vline(c.x + 5., c.y - 7. ..=c.y + 7., Stroke::new(2.0_f32, ink));
                }
            }
        });
    }
}

fn preview_accent(settings: &Settings) -> Color32 {
    match settings.appearance.accent {
        AccentMode::Custom([r, g, b]) => Color32::from_rgb(r, g, b),
        AccentMode::AlbumAuto => Color32::from_rgb(86, 178, 198),
    }
}

fn preview_text_color(settings: &Settings, accent: Color32) -> Color32 {
    match settings.typography.text_color {
        TextColorMode::White => Color32::WHITE,
        TextColorMode::AccentTint => accent.lerp_to_gamma(Color32::WHITE, 0.62),
        TextColorMode::AlbumGradient => accent.lerp_to_gamma(Color32::WHITE, 0.25),
    }
}

fn draw_weighted_text(
    p: &egui::Painter,
    pos: egui::Pos2,
    anchor: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    weight: u32,
) {
    p.text(pos, anchor, text, font.clone(), color);
    let extra = if weight >= 900 {
        0.75
    } else if weight >= 800 {
        0.45
    } else if weight >= 700 {
        0.22
    } else {
        0.0
    };
    if extra > 0.0 {
        p.text(pos + vec2(extra, 0.), anchor, text, font, color.gamma_multiply(0.85));
    }
}

/// GPU-interpolated soft radial glow with zero hard edges or rings.
fn soft_radial_glow(p: &egui::Painter, center: egui::Pos2, radius: f32, color: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    const SEGMENTS: u32 = 28;
    for i in 0..SEGMENTS {
        let a = i as f32 * (std::f32::consts::TAU / SEGMENTS as f32);
        mesh.colored_vertex(
            center + vec2(a.cos(), a.sin()) * radius,
            Color32::TRANSPARENT,
        );
    }
    for i in 0..SEGMENTS {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % SEGMENTS);
    }
    p.add(egui::Shape::mesh(mesh));
}

fn draw_preview_backdrop(
    p: &egui::Painter,
    rect: Rect,
    radius: f32,
    settings: &Settings,
    accent: Color32,
    time: f32,
) {
    let a = &settings.appearance;
    let t = &settings.typography;
    let animated = a.animate_background && !a.low_power && !t.reduced_motion;
    let phase = if animated { time } else { 0.0 };
    let clip = p.with_clip_rect(rect.shrink(1.));
    let base = Color32::from_rgb(13, 16, 20);
    p.rect_filled(rect, radius, base);

    let secondary = Color32::from_rgb(
        accent.b().saturating_add(24),
        accent.r().saturating_add(16),
        accent.g().saturating_add(40),
    );
    let glow_strength = (1.0 - a.darkening).clamp(0.12, 1.0);
    let softness = 0.78 + (a.blur as f32 / 40.0) * 0.62;

    match a.backdrop {
        BackdropMode::SolidDark => {}
        BackdropMode::StaticGradient => {
            gradient(&clip, rect, accent.gamma_multiply(0.75 * glow_strength));
        }
        BackdropMode::LiquidColorWave => {
            let angle = phase * 0.42;
            let o1 = rect.center()
                + vec2(angle.cos() * rect.width() * 0.28, angle.sin() * rect.height() * 0.26);
            let o2 = rect.center()
                + vec2(
                    (angle + 2.4).cos() * rect.width() * 0.30,
                    (angle + 2.4).sin() * rect.height() * 0.28,
                );
            soft_radial_glow(
                &clip,
                o1,
                rect.height() * (1.15 * softness),
                accent.gamma_multiply(0.42 * glow_strength),
            );
            soft_radial_glow(
                &clip,
                o2,
                rect.height() * (1.05 * softness),
                secondary.gamma_multiply(0.36 * glow_strength),
            );
        }
        BackdropMode::SpinningBlur => {
            let angle = phase * 0.32;
            for (k, col) in [accent, secondary, accent.lerp_to_gamma(Color32::WHITE, 0.22)]
                .into_iter()
                .enumerate()
            {
                let a_k = angle + k as f32 * (std::f32::consts::TAU / 3.0);
                let center = rect.center()
                    + vec2(a_k.cos() * rect.width() * 0.26, a_k.sin() * rect.height() * 0.24);
                soft_radial_glow(
                    &clip,
                    center,
                    rect.height() * (1.10 * softness),
                    col.gamma_multiply(0.38 * glow_strength),
                );
            }
        }
    }
    if a.darkening > 0.02 {
        p.rect_filled(
            rect,
            radius,
            Color32::from_black_alpha((a.darkening * 140.0).round() as u8),
        );
    }
}

fn measure_words(p: &egui::Painter, words: &[&str], font: &FontId, color: Color32) -> (Vec<(f32, f32)>, f32) {
    let space_w = p.layout_no_wrap(" ".into(), font.clone(), color).size().x;
    let mut metrics = Vec::with_capacity(words.len());
    let mut total = 0.0_f32;
    for (i, word) in words.iter().enumerate() {
        let word_w = p.layout_no_wrap((*word).into(), font.clone(), color).size().x;
        let adv = if i + 1 < words.len() {
            word_w + space_w
        } else {
            word_w
        };
        metrics.push((word_w, adv));
        total += adv;
    }
    (metrics, total)
}

#[allow(clippy::too_many_arguments)]
fn draw_animated_words(
    p: &egui::Painter,
    clip_rect: Rect,
    text: &str,
    center_y: f32,
    start_x: f32,
    size: f32,
    face: &egui::FontFamily,
    color: Color32,
    accent: Color32,
    settings: &Settings,
    phase: f32,
    alpha: f32,
    weight: u32,
    classic_slide: bool,
    cascade_raw_t: Option<f32>,
) {
    use WordAnimation::*;
    let t = &settings.typography;
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return;
    }
    let font = FontId::new(size, face.clone());
    let (metrics, _) = measure_words(p, &words, &font, color);
    let count = words.len() as f32;
    let mode = if classic_slide { Fill } else { t.word_animation };
    let base_clip = p.with_clip_rect(clip_rect);
    let mut x = start_x;

    for (i, (word, (word_w, adv))) in words.iter().zip(metrics.iter()).enumerate() {
        let cascade_t = if let Some(raw_t) = cascade_raw_t {
            if !t.reduced_motion {
                ((raw_t * 1.55) - i as f32 * 0.14).clamp(0.0, 1.0)
            } else {
                1.0
            }
        } else {
            1.0
        };
        let cascade_dy = (1.0 - cascade_t) * 14.0;
        let word_alpha = alpha * (0.15 + 0.85 * cascade_t);

        let progress = if t.word_by_word {
            (phase * count - i as f32).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let active = progress > 0.0 && progress < 1.0;
        let pulse = (progress * std::f32::consts::PI).sin();
        let dy = match mode {
            _ if t.reduced_motion => 0.0,
            Glow if active => -size * 0.055 * pulse,
            Rise => size * 0.12 * (1.0 - progress),
            Bounce => -size * 0.15 * pulse,
            Wave => size * 0.09 * (progress * std::f32::consts::TAU).sin(),
            _ => 0.0,
        };
        let pos = pos2(x, center_y + cascade_dy + dy);
        let scale = if !t.reduced_motion && mode == Pop {
            1.0 + 0.09 * pulse
        } else {
            1.0
        };
        let dim = match mode {
            Focus => 0.34,
            Glow => 0.42,
            _ => 0.56,
        };
        let lit_color = if mode == Karaoke {
            accent.lerp_to_gamma(Color32::WHITE, 0.2)
        } else {
            color
        };

        // Unsung base word
        draw_weighted_text(
            &base_clip,
            pos,
            Align2::LEFT_CENTER,
            word,
            font.clone(),
            color.gamma_multiply(dim * word_alpha),
            weight,
        );

        // Luminous letter-hugging bloom for Glow mode (or subtle glow when Radiant/Soft)
        let glow_level = t.glow.min(2) as f32;
        if glow_level > 0.0 && !classic_slide && progress > 0.0 {
            let bloom_strength = if mode == Glow {
                let tail = if progress >= 1.0 { 0.30 } else { 0.25 + 0.75 * pulse };
                tail * (0.45 + 0.55 * glow_level)
            } else if active {
                pulse * 0.24 * glow_level
            } else {
                0.0
            };
            if bloom_strength > 0.02 {
                let glow_col = if mode == Karaoke { accent } else { color };
                let radius_px = if mode == Glow {
                    0.9 + glow_level * 0.85
                } else {
                    0.7 + glow_level * 0.45
                };
                for k in 0..8 {
                    let angle = k as f32 * std::f32::consts::FRAC_PI_4;
                    let offset = vec2(angle.cos(), angle.sin()) * radius_px;
                    base_clip.text(
                        pos + offset,
                        Align2::LEFT_CENTER,
                        word,
                        font.clone(),
                        glow_col.gamma_multiply((bloom_strength * 0.09 * word_alpha).min(0.24)),
                    );
                }
            }
        }

        // Lit active/completed portion
        if progress > 0.0 {
            let word_font = FontId::new(size * scale, face.clone());
            if mode == Glow && !classic_slide {
                // Soft word-by-word illumination without a hard rectangular clip
                let lit_a = (dim + (1.0 - dim) * progress.powf(0.75)) * word_alpha;
                draw_weighted_text(
                    &base_clip,
                    pos,
                    Align2::LEFT_CENTER,
                    word,
                    word_font,
                    lit_color.gamma_multiply(lit_a),
                    weight,
                );
            } else if mode == Typewriter {
                let chars: Vec<char> = word.chars().collect();
                let show_n = ((progress * chars.len() as f32).ceil() as usize).min(chars.len());
                if show_n > 0 {
                    let prefix: String = chars[..show_n].iter().collect();
                    draw_weighted_text(
                        &base_clip,
                        pos,
                        Align2::LEFT_CENTER,
                        &prefix,
                        word_font,
                        lit_color.gamma_multiply(word_alpha),
                        weight,
                    );
                }
            } else {
                let mut word_clip = clip_rect;
                word_clip.max.x = (x + word_w * progress + 1.0).min(clip_rect.max.x);
                let cp = p.with_clip_rect(word_clip);
                draw_weighted_text(
                    &cp,
                    pos,
                    Align2::LEFT_CENTER,
                    word,
                    word_font,
                    lit_color.gamma_multiply(word_alpha),
                    weight,
                );
            }
        }

        x += *adv;
    }
}

pub fn sample(ui: &mut Ui, settings: &Settings) {
    let a = &settings.appearance;
    let t = &settings.typography;
    let pal = palette(ui);
    let h = (a.pill_height as f32)
        .max(t.font_size * 1.45 + 16.)
        .clamp(46., 76.);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 126.), Sense::hover());
    if !ui.is_rect_visible(area) {
        return;
    }
    let time = ui.input(|i| i.time) as f32;
    let phase = if t.reduced_motion {
        0.68
    } else {
        (time / 3.4).fract()
    };
    let p = ui.painter_at(area);
    let accent = preview_accent(settings);
    let canvas_bg = if pal.dark {
        Color32::from_rgb(20, 23, 28)
    } else {
        Color32::from_rgb(228, 233, 238)
    };
    p.rect(
        area,
        12.,
        canvas_bg,
        Stroke::new(1.0_f32, pal.border),
        egui::StrokeKind::Inside,
    );
    // Subtle desktop wallpaper glow behind the pill so opacity & notch read clearly.
    let wall = p.with_clip_rect(area.shrink(1.));
    soft_radial_glow(
        &wall,
        area.left_top() + vec2(area.width() * 0.24, area.height() * 0.28),
        120.,
        accent.gamma_multiply(if pal.dark { 0.22 } else { 0.24 }),
    );
    soft_radial_glow(
        &wall,
        area.right_bottom() - vec2(area.width() * 0.22, area.height() * 0.22),
        110.,
        Color32::from_rgb(122, 148, 210).gamma_multiply(if pal.dark { 0.16 } else { 0.18 }),
    );

    let w = (a.pill_width as f32).min(area.width() - 36.);
    let attached = a.attached && !settings.behavior.floating;
    let r = Rect::from_center_size(
        area.center_top() + vec2(0., if attached { h / 2. + 1. } else { 52. }),
        vec2(w, h),
    );
    let bg_time = if a.animate_background && !a.low_power && !t.reduced_motion {
        time
    } else {
        0.
    };
    let intensity = match a.backdrop {
        BackdropMode::SolidDark => 0.,
        BackdropMode::SpinningBlur => 0.34 + 0.09 * (bg_time * 0.6).sin(),
        BackdropMode::LiquidColorWave => 0.26 + 0.08 * (bg_time * 0.9).sin(),
        BackdropMode::StaticGradient => 0.28,
    };
    let bg = Color32::from_gray(12)
        .lerp_to_gamma(accent, intensity * (1. - a.darkening))
        .gamma_multiply(a.opacity);
    island(&p, r, attached, (a.pill_radius as f32).min(h / 2.), bg);
    if !attached {
        p.rect_stroke(
            r,
            (a.pill_radius as f32).min(h / 2.),
            Stroke::new(1.0_f32, Color32::from_white_alpha(26)),
            egui::StrokeKind::Inside,
        );
    }

    let mut content = r.shrink2(vec2(14., 0.));
    if a.show_cover_art {
        let d = (a.cover_art_size as f32).min(h - 14.);
        let art = Rect::from_center_size(content.left_center() + vec2(d / 2., 0.), vec2(d, d));
        gradient(&p, art, accent);
        p.circle_filled(art.center(), d * 0.24, Color32::from_white_alpha(45));
        content.min.x += d + 9.;
    }
    if a.show_waveform {
        let sens = settings.system.wasapi_sensitivity.clamp(0.3, 2.2);
        for i in 0..4 {
            let bar = content.right_center() - vec2(5. * i as f32, 0.);
            let wave = if t.reduced_motion {
                0.55
            } else {
                0.5 + 0.5 * (time * 5.8 + i as f32 * 1.7).sin()
            };
            let bar_h = (5. + 11. * wave * (0.45 + 0.35 * sens)).min(h - 14.);
            p.rect_filled(
                Rect::from_center_size(bar, vec2(2.8, bar_h)),
                1.5,
                Color32::from_white_alpha(225),
            );
        }
        content.max.x -= 24.;
    }

    let lang = settings.lyrics.translation_language.as_str();
    let sub = match t.second_line {
        SecondLineMode::Off => "",
        SecondLineMode::NextLine => "Until the morning",
        SecondLineMode::Romanization => "Ongaku o nagashite",
        SecondLineMode::Translation => sample_translation(lang)[0],
    };
    let line = if t.second_line == SecondLineMode::Romanization {
        sample_translation("ja")[0]
    } else if t.second_line == SecondLineMode::Translation && lang == "en" {
        sample_translation("es")[0]
    } else {
        "Let the music play"
    };
    let line = if t.font_size > 32. { "Music" } else { line };
    let face = preview_face(&p, &t.font_family);
    let size = t
        .font_size
        .min(if sub.is_empty() { h * 0.60 } else { h * 0.42 })
        .min(content.width() / 10.);
    let color = preview_text_color(settings, accent);
    let probe_font = FontId::new(size, face.clone());
    let words: Vec<&str> = line.split_whitespace().collect();
    let (_, measured) = measure_words(&p, &words, &probe_font, color);
    let size = size * (content.width() / measured.max(1.)).min(1.);
    let fit_font = FontId::new(size, face.clone());
    let (_, total_w) = measure_words(&p, &words, &fit_font, color);
    let (start_x, anchor, sub_x) = match t.text_align {
        TextAlign::Left => (content.left(), Align2::LEFT_CENTER, content.left()),
        TextAlign::Center => (
            content.center().x - total_w * 0.5,
            Align2::CENTER_CENTER,
            content.center().x,
        ),
        TextAlign::Right => (content.right() - total_w, Align2::RIGHT_CENTER, content.right()),
    };
    let line_offset = if sub.is_empty() {
        0.
    } else {
        size * 0.36 * t.line_spacing.clamp(0.85, 1.35)
    };
    let y = content.center().y - line_offset;

    draw_animated_words(
        &p,
        content,
        line,
        y,
        start_x,
        size,
        &face,
        color,
        accent,
        settings,
        phase,
        1.0,
        t.font_weight.min(700),
        t.island_classic_slide,
        None,
    );
    if !sub.is_empty() {
        p.with_clip_rect(content).text(
            pos2(sub_x, content.center().y + size * 0.48 * t.line_spacing.clamp(0.85, 1.35)),
            anchor,
            sub,
            FontId::proportional((size * 0.66).max(9.)),
            Color32::from_white_alpha(152),
        );
    }

    let placement_label = if settings.behavior.floating {
        "Floating pill"
    } else if a.attached {
        "Top center notch"
    } else {
        "Top center pill"
    };
    let style_label = if t.island_classic_slide {
        "Classic slide"
    } else {
        "Match fullscreen"
    };
    p.text(
        area.center_bottom() - vec2(0., 13.),
        Align2::CENTER_CENTER,
        format!("{placement_label}   /   {:.0} px   /   {style_label}", t.font_size),
        FontId::proportional(11.5),
        pal.muted,
    );
    if !t.reduced_motion && ui.input(|i| i.focused && !i.viewport().minimized.unwrap_or(false)) {
        ui.ctx()
            .request_repaint_after(Duration::from_millis(if a.low_power { 67 } else { 33 }));
    }
}

/// Live multiline animated lyrics preview for the Effects page.
pub fn motion_sample(ui: &mut Ui, settings: &Settings) {
    const LINES: [&str; 4] = [
        "Hold the silence in the dark",
        "Let the music carry on",
        "Every chorus finds a spark",
        "Until the morning light is drawn",
    ];
    const MOTION_NAMES: [&str; 12] = [
        "Slide",
        "Fade",
        "Flow",
        "Spring",
        "Cinematic",
        "Wheel",
        "Swipe",
        "Zoom",
        "Flip",
        "Depth",
        "Cascade",
        "Scale",
    ];

    let a = &settings.appearance;
    let t = &settings.typography;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 144.), Sense::hover());
    if !ui.is_rect_visible(area) {
        return;
    }

    let time = ui.input(|i| i.time) as f32;
    let accent = preview_accent(settings);
    let p = ui.painter_at(area);
    let pal = palette(ui);
    draw_preview_backdrop(&p, area, 12., settings, accent, time);
    p.rect_stroke(
        area,
        12.,
        Stroke::new(1.0_f32, pal.border),
        egui::StrokeKind::Inside,
    );

    let stage = Rect::from_min_max(
        area.min + vec2(18., 12.),
        pos2(area.max.x - 18., area.bottom() - 26.),
    );
    let stage_clip = p.with_clip_rect(stage);

    let line_dur = 2.4_f32;
    let cycle = if t.reduced_motion {
        1.45
    } else {
        time / line_dur
    };
    let active_idx = (cycle.floor() as usize) % LINES.len();
    let prev_idx = (active_idx + LINES.len() - 1) % LINES.len();
    let next_idx = (active_idx + 1) % LINES.len();
    let line_frac = if t.reduced_motion {
        0.65
    } else {
        cycle.fract()
    };
    let raw_t = if t.reduced_motion {
        1.0
    } else {
        (line_frac * line_dur / 0.56).clamp(0.0, 1.0)
    };
    let eased = match t.line_motion {
        3 | 11 => {
            if raw_t >= 1.0 {
                1.0
            } else {
                (1.0 - (-6.0 * raw_t).exp() * (raw_t * 10.5).cos()).clamp(0.0, 1.12)
            }
        }
        2 => 1.0 - (1.0 - raw_t).powi(3),
        _ => 1.0 - (1.0 - raw_t).powi(2),
    };
    let rem = 1.0 - eased;

    let single_focus = !t.surrounding_lines || matches!(t.line_motion, 4 | 6 | 7 | 8 | 10);
    let face = preview_face(&p, &t.font_family);
    let color = preview_text_color(settings, accent);

    let center_y = stage.center().y;
    let base_size = if single_focus { 21.0_f32 } else { 17.5_f32 };
    let row_gap = 28.0_f32;
    let scroll_y = if !single_focus && matches!(t.line_motion, 0 | 2 | 3 | 5 | 9) {
        rem * row_gap
    } else {
        0.0
    };

    let aligned_x = |w: f32| match t.text_align {
        TextAlign::Left => stage.left(),
        TextAlign::Center => stage.center().x - w * 0.5,
        TextAlign::Right => stage.right() - w,
    };

    if !single_focus {
        for (line_text, base_y, base_alpha, stagger) in [
            (LINES[prev_idx], center_y - row_gap, 0.34_f32, 0.0_f32),
            (LINES[next_idx], center_y + row_gap, 0.38_f32, 0.14_f32),
        ] {
            let mut size = base_size * 0.78;
            if t.line_motion == 5 {
                size *= 0.88;
            } else if t.line_motion == 9 {
                size *= 0.82;
            }
            let font = FontId::new(size, face.clone());
            let w = stage_clip
                .layout_no_wrap(line_text.into(), font.clone(), color)
                .size()
                .x;
            let scale_fit = (stage.width() / w.max(1.)).min(1.);
            let font = FontId::new(size * scale_fit, face.clone());
            let fit_w = stage_clip
                .layout_no_wrap(line_text.into(), font.clone(), color)
                .size()
                .x;
            let wave_dx = if t.line_motion == 2 {
                rem * 12. * (1.0 - stagger)
            } else {
                0.0
            };
            let fade = if t.line_motion == 1 {
                base_alpha * (0.45 + 0.55 * eased.clamp(0., 1.))
            } else {
                base_alpha
            };
            let x = aligned_x(fit_w) + wave_dx;
            let y = base_y + scroll_y;
            stage_clip.text(
                pos2(x, y),
                Align2::LEFT_CENTER,
                line_text,
                font,
                color.gamma_multiply(fade),
            );
        }
    }

    let active_text = LINES[active_idx];
    let mut active_scale = match t.line_motion {
        4 => 1.0 - 0.08 * rem,
        5 => 1.0 - 0.14 * rem.clamp(0., 1.),
        7 => 1.0 - 0.28 * rem.clamp(0., 1.),
        8 => 0.35 + 0.65 * eased.clamp(0., 1.),
        9 => 1.0 - 0.22 * rem.clamp(0., 1.),
        11 => 0.85 + 0.15 * eased,
        _ => 1.0,
    };
    let active_dx = match t.line_motion {
        6 => rem.clamp(0., 1.) * 54.,
        _ => 0.0,
    };
    let active_dy = match t.line_motion {
        4 => rem.clamp(0., 1.) * 12.,
        8 => -rem.clamp(0., 1.) * 8.,
        9 => rem.clamp(0., 1.) * 8.,
        _ => 0.0,
    };
    let active_fade = if matches!(t.line_motion, 1 | 4 | 6 | 7 | 8 | 9 | 10 | 11) {
        (1.0 - rem.clamp(0., 1.) * 0.85).clamp(0.15, 1.0)
    } else {
        1.0
    };

    let words: Vec<&str> = active_text.split_whitespace().collect();
    let probe_font = FontId::new(base_size * active_scale, face.clone());
    let (_, measured) = measure_words(&stage_clip, &words, &probe_font, color);
    if measured > stage.width() {
        active_scale *= stage.width() / measured;
    }
    let active_size = (base_size * active_scale).max(10.);
    let active_font = FontId::new(active_size, face.clone());
    let (_, total_w) = measure_words(&stage_clip, &words, &active_font, color);
    let start_x = aligned_x(total_w) + active_dx;
    let base_y = center_y + scroll_y + active_dy;
    let word_phase = if t.reduced_motion {
        0.65
    } else {
        ((line_frac - 0.08) / 0.84).clamp(0.0, 1.0)
    };

    draw_animated_words(
        &p,
        stage,
        active_text,
        base_y,
        start_x,
        active_size,
        &face,
        color,
        accent,
        settings,
        word_phase,
        active_fade,
        t.font_weight,
        false,
        (t.line_motion == 10).then_some(raw_t),
    );

    let motion_name = MOTION_NAMES
        .get(t.line_motion as usize)
        .copied()
        .unwrap_or("Slide");
    let word_name = if t.reduced_motion {
        "Reduced motion"
    } else if !t.word_by_word {
        "Line highlight"
    } else {
        match t.word_animation {
            WordAnimation::Fill => "Fill",
            WordAnimation::Glow => "Glow",
            WordAnimation::Pop => "Pop",
            WordAnimation::Rise => "Rise",
            WordAnimation::Karaoke => "Karaoke",
            WordAnimation::Focus => "Focus",
            WordAnimation::Bounce => "Bounce",
            WordAnimation::Wave => "Wave",
            WordAnimation::Typewriter => "Typewriter",
        }
    };
    p.text(
        area.center_bottom() - vec2(0., 12.),
        Align2::CENTER_CENTER,
        format!("{motion_name}   /   {word_name}"),
        FontId::proportional(11.5),
        Color32::from_white_alpha(190),
    );
    if !t.reduced_motion && ui.input(|i| i.focused && !i.viewport().minimized.unwrap_or(false)) {
        ui.ctx()
            .request_repaint_after(Duration::from_millis(if a.low_power { 67 } else { 33 }));
    }
}

/// Live preview card for the Full screen and Styles pages.
pub fn fullscreen_sample(ui: &mut Ui, settings: &Settings, show_style_caption: bool) {
    const LAYOUT_NAMES: [&str; 7] = [
        "Split",
        "Mirrored",
        "Poster",
        "Lyrics only",
        "Vinyl",
        "Stage",
        "Captions",
    ];
    let a = &settings.appearance;
    let t = &settings.typography;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 148.), Sense::hover());
    if !ui.is_rect_visible(area) {
        return;
    }
    let time = ui.input(|i| i.time) as f32;
    let accent = preview_accent(settings);
    let p = ui.painter_at(area);
    let pal = palette(ui);
    draw_preview_backdrop(&p, area, 12., settings, accent, time);
    p.rect_stroke(
        area,
        12.,
        Stroke::new(1.0_f32, pal.border),
        egui::StrokeKind::Inside,
    );

    let stage = Rect::from_min_max(
        area.min + vec2(12., 10.),
        pos2(area.max.x - 12., area.bottom() - 24.),
    );
    let layout = a.stage_layout.min(6);
    let animated = a.animate_background && !a.low_power && !t.reduced_motion;

    // Draw cover / vinyl region according to stage_layout and compute lyrics box.
    let lyrics_box = match layout {
        0 => {
            // Split: cover left, lyrics right
            let side = (stage.height() - 16.).min(84.);
            let art = Rect::from_center_size(
                pos2(stage.left() + side * 0.5 + 10., stage.center().y),
                vec2(side, side),
            );
            gradient(&p, art, accent);
            p.rect_stroke(
                art,
                8.,
                Stroke::new(1.0_f32, Color32::from_white_alpha(48)),
                egui::StrokeKind::Inside,
            );
            Rect::from_min_max(pos2(art.right() + 18., stage.top()), stage.max)
        }
        1 => {
            // Mirrored: lyrics left, cover right
            let side = (stage.height() - 16.).min(84.);
            let art = Rect::from_center_size(
                pos2(stage.right() - side * 0.5 - 10., stage.center().y),
                vec2(side, side),
            );
            gradient(&p, art, accent);
            p.rect_stroke(
                art,
                8.,
                Stroke::new(1.0_f32, Color32::from_white_alpha(48)),
                egui::StrokeKind::Inside,
            );
            Rect::from_min_max(stage.min, pos2(art.left() - 18., stage.bottom()))
        }
        2 => {
            // Poster: full-bleed left artwork fading directly to transparent over the live backdrop
            let art_w = area.width() * 0.48;
            let art_r = Rect::from_min_max(
                area.min + vec2(1., 1.),
                pos2(area.left() + art_w, area.bottom() - 1.),
            );
            let clip = p.with_clip_rect(art_r);
            let top_left = accent.lerp_to_gamma(Color32::WHITE, 0.12);
            let bot_left = accent.lerp_to_gamma(Color32::BLACK, 0.56);
            let mid_x = art_r.left() + art_w * 0.46;
            let mid_top = top_left.lerp_to_gamma(Color32::BLACK, 0.24).gamma_multiply(0.72);
            let mid_bot = bot_left.gamma_multiply(0.68);
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(art_r.left_top(), top_left);
            mesh.colored_vertex(pos2(mid_x, art_r.top()), mid_top);
            mesh.colored_vertex(art_r.right_top(), Color32::TRANSPARENT);
            mesh.colored_vertex(art_r.left_bottom(), bot_left);
            mesh.colored_vertex(pos2(mid_x, art_r.bottom()), mid_bot);
            mesh.colored_vertex(art_r.right_bottom(), Color32::TRANSPARENT);
            mesh.add_triangle(0, 1, 4);
            mesh.add_triangle(0, 4, 3);
            mesh.add_triangle(1, 2, 5);
            mesh.add_triangle(1, 5, 4);
            clip.add(egui::Shape::mesh(mesh));
            Rect::from_min_max(pos2(area.left() + art_w * 0.72, stage.top()), pos2(stage.right() - 8., stage.bottom()))
        }
        4 => {
            // Vinyl: spinning disc on left, lyrics on right
            let rad = (stage.height() * 0.44).min(42.);
            let c = pos2(stage.left() + rad + 12., stage.center().y);
            p.circle_filled(c, rad, Color32::from_gray(22));
            p.circle_stroke(c, rad * 0.78, Stroke::new(1.0_f32, Color32::from_white_alpha(32)));
            p.circle_stroke(c, rad * 0.56, Stroke::new(1.0_f32, Color32::from_white_alpha(26)));
            p.circle_filled(c, rad * 0.34, accent);
            let spin = if animated { time * 1.1 } else { 0.4 };
            let mark = c + vec2(spin.cos(), spin.sin()) * (rad * 0.66);
            p.circle_filled(mark, 2.2, Color32::from_white_alpha(110));
            p.circle_filled(c, 3.5, Color32::from_gray(14));
            Rect::from_min_max(pos2(c.x + rad + 18., stage.top()), stage.max)
        }
        5 => {
            // Stage: compact cover centered on top, lyrics below
            let side = 32.;
            let art = Rect::from_center_size(pos2(stage.center().x, stage.top() + 18.), vec2(side, side));
            gradient(&p, art, accent);
            Rect::from_min_max(pos2(stage.left() + 12., art.bottom() + 6.), pos2(stage.right() - 12., stage.bottom()))
        }
        6 => {
            // Captions: larger centered cover on top, 2 caption lines at bottom
            let side = 46.;
            let art = Rect::from_center_size(pos2(stage.center().x, stage.top() + 25.), vec2(side, side));
            gradient(&p, art, accent);
            Rect::from_min_max(pos2(stage.left() + 14., art.bottom() + 6.), pos2(stage.right() - 14., stage.bottom()))
        }
        _ => {
            // Lyrics only
            stage.shrink2(vec2(12., 0.))
        }
    };

    let lang = settings.lyrics.translation_language.as_str();
    let sub = match t.second_line {
        SecondLineMode::Off => "",
        SecondLineMode::NextLine => "Until the morning",
        SecondLineMode::Romanization => "Ongaku o nagashite",
        SecondLineMode::Translation => sample_translation(lang)[0],
    };
    let active_text = if t.second_line == SecondLineMode::Romanization {
        sample_translation("ja")[0]
    } else if t.second_line == SecondLineMode::Translation && lang == "en" {
        sample_translation("es")[0]
    } else {
        "Let the music play"
    };
    let face = preview_face(&p, &t.font_family);
    let color = preview_text_color(settings, accent);
    let active_sz = ((t.stage_font_size as f32) * 0.29).clamp(11.5, 22.0);
    let words: Vec<&str> = active_text.split_whitespace().collect();
    let probe_font = FontId::new(active_sz, face.clone());
    let (_, measured) = measure_words(&p, &words, &probe_font, color);
    let active_sz = active_sz * (lyrics_box.width() / measured.max(1.)).min(1.);
    let fit_font = FontId::new(active_sz, face.clone());
    let (_, total_w) = measure_words(&p, &words, &fit_font, color);

    let eff_align = if matches!(layout, 5 | 6) {
        TextAlign::Center
    } else {
        t.text_align
    };
    let aligned_x = |w: f32| match eff_align {
        TextAlign::Left => lyrics_box.left(),
        TextAlign::Center => lyrics_box.center().x - w * 0.5,
        TextAlign::Right => lyrics_box.right() - w,
    };

    let line_gap = (active_sz * (0.95 + t.stage_gap_em * 0.52)).clamp(19.0, 32.0);
    let center_y = lyrics_box.center().y - if sub.is_empty() { 0. } else { 5. };
    let phase = if t.reduced_motion {
        0.65
    } else {
        (time / 3.0).fract()
    };

    let clip = p.with_clip_rect(lyrics_box);
    if t.surrounding_lines && layout != 6 {
        let prev_sz = active_sz * 0.76;
        let prev_font = FontId::new(prev_sz, face.clone());
        let prev_text = "Hold the silence";
        let prev_w = clip.layout_no_wrap(prev_text.into(), prev_font.clone(), color).size().x;
        clip.text(
            pos2(aligned_x(prev_w), center_y - line_gap),
            Align2::LEFT_CENTER,
            prev_text,
            prev_font,
            color.gamma_multiply(0.32),
        );

        let next_text = if t.bg_vocals { "(Ooh, carry on)" } else { "Until the morning" };
        let next_sz = if t.bg_vocals { active_sz * 0.68 } else { active_sz * 0.76 };
        let next_font = FontId::new(next_sz, face.clone());
        let next_w = clip.layout_no_wrap(next_text.into(), next_font.clone(), color).size().x;
        let next_x = if t.duet_colors && !matches!(layout, 5 | 6) {
            (lyrics_box.left() + lyrics_box.width() * 0.42).min(lyrics_box.right() - next_w)
        } else {
            aligned_x(next_w)
        };
        let next_col = if t.duet_colors {
            Color32::from_rgb(245, 178, 198).gamma_multiply(0.58)
        } else {
            color.gamma_multiply(0.36)
        };
        let sub_shift = if sub.is_empty() { 0. } else { active_sz * 0.55 };
        clip.text(
            pos2(next_x, center_y + line_gap + sub_shift),
            Align2::LEFT_CENTER,
            next_text,
            next_font,
            next_col,
        );
    }

    draw_animated_words(
        &p,
        lyrics_box,
        active_text,
        center_y,
        aligned_x(total_w),
        active_sz,
        &face,
        color,
        accent,
        settings,
        phase,
        1.0,
        t.font_weight,
        false,
        None,
    );

    if !sub.is_empty() {
        let sub_font = FontId::proportional((active_sz * 0.54).max(9.5));
        let sub_w = clip.layout_no_wrap(sub.into(), sub_font.clone(), color).size().x;
        clip.text(
            pos2(aligned_x(sub_w), center_y + active_sz * 0.78),
            Align2::LEFT_CENTER,
            sub,
            sub_font,
            Color32::from_white_alpha(168),
        );
    }

    let caption = if show_style_caption {
        let bg_name = match a.backdrop {
            BackdropMode::LiquidColorWave => "Album motion",
            BackdropMode::SpinningBlur => "Spinning blur",
            BackdropMode::StaticGradient => "Static gradient",
            BackdropMode::SolidDark => "Solid dark",
        };
        format!(
            "{bg_name}   /   Blur {}   /   Darkening {:.0}%",
            a.blur,
            a.darkening * 100.
        )
    } else {
        format!(
            "{}   /   {} px   /   {:.2} em gap",
            LAYOUT_NAMES[layout as usize], t.stage_font_size, t.stage_gap_em
        )
    };
    p.text(
        area.center_bottom() - vec2(0., 11.),
        Align2::CENTER_CENTER,
        caption,
        FontId::proportional(11.5),
        Color32::from_white_alpha(190),
    );
    if !t.reduced_motion && ui.input(|i| i.focused && !i.viewport().minimized.unwrap_or(false)) {
        ui.ctx()
            .request_repaint_after(Duration::from_millis(if a.low_power { 67 } else { 33 }));
    }
}

/// Live typography preview for the Text page (font, weight, alignment, wrapped line spacing, glow, second line).
pub fn text_sample(ui: &mut Ui, settings: &Settings) {
    let a = &settings.appearance;
    let t = &settings.typography;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 138.), Sense::hover());
    if !ui.is_rect_visible(area) {
        return;
    }
    let time = ui.input(|i| i.time) as f32;
    let accent = preview_accent(settings);
    let p = ui.painter_at(area);
    let pal = palette(ui);
    draw_preview_backdrop(&p, area, 12., settings, accent, time);
    p.rect_stroke(
        area,
        12.,
        Stroke::new(1.0_f32, pal.border),
        egui::StrokeKind::Inside,
    );

    let box_r = Rect::from_min_max(
        area.min + vec2(18., 12.),
        pos2(area.max.x - 18., area.bottom() - 24.),
    );
    let face = preview_face(&p, &t.font_family);
    let color = preview_text_color(settings, accent);
    let lang = settings.lyrics.translation_language.as_str();
    let sub = match t.second_line {
        SecondLineMode::Off => "",
        SecondLineMode::NextLine => "Until the morning light arrives",
        SecondLineMode::Romanization => "Ongaku o nagashite asa made",
        SecondLineMode::Translation => sample_translation(lang)[0],
    };
    let (line1, line2) = if t.second_line == SecondLineMode::Romanization {
        (sample_translation("ja")[0], sample_translation("ja")[1])
    } else if t.second_line == SecondLineMode::Translation && lang == "en" {
        (sample_translation("es")[0], sample_translation("es")[1])
    } else {
        ("Let the music carry on", "through every quiet night")
    };
    let base_sz = if sub.is_empty() { 20.0_f32 } else { 18.0_f32 };
    let words1: Vec<&str> = line1.split_whitespace().collect();
    let probe = FontId::new(base_sz, face.clone());
    let (_, w1) = measure_words(&p, &words1, &probe, color);
    let sz = base_sz * (box_r.width() / w1.max(1.)).min(1.);
    let fit = FontId::new(sz, face.clone());
    let (_, w1) = measure_words(&p, &words1, &fit, color);
    let words2: Vec<&str> = line2.split_whitespace().collect();
    let (_, w2) = measure_words(&p, &words2, &fit, color);

    let aligned_x = |w: f32| match t.text_align {
        TextAlign::Left => box_r.left(),
        TextAlign::Center => box_r.center().x - w * 0.5,
        TextAlign::Right => box_r.right() - w,
    };
    let row_step = sz * 1.15 * t.line_spacing.clamp(0.8, 1.5);
    let top_y = box_r.center().y - row_step * 0.5 - if sub.is_empty() { 0. } else { 9. };
    let phase = if t.reduced_motion {
        0.62
    } else {
        (time / 3.6).fract()
    };

    draw_animated_words(
        &p,
        box_r,
        line1,
        top_y,
        aligned_x(w1),
        sz,
        &face,
        color,
        accent,
        settings,
        (phase * 2.0).min(1.0),
        1.0,
        t.font_weight,
        false,
        None,
    );
    draw_animated_words(
        &p,
        box_r,
        line2,
        top_y + row_step,
        aligned_x(w2),
        sz,
        &face,
        color,
        accent,
        settings,
        ((phase - 0.5) * 2.0).clamp(0.0, 1.0),
        1.0,
        t.font_weight,
        false,
        None,
    );
    if !sub.is_empty() {
        let sub_font = FontId::proportional((sz * 0.64).max(10.5));
        let sub_w = p.layout_no_wrap(sub.into(), sub_font.clone(), color).size().x;
        p.with_clip_rect(box_r).text(
            pos2(aligned_x(sub_w), top_y + row_step + sz * 0.92),
            Align2::LEFT_CENTER,
            sub,
            sub_font,
            Color32::from_white_alpha(178),
        );
    }

    let glow_name = match t.glow {
        0 => "Glow off",
        1 => "Soft glow",
        _ => "Radiant glow",
    };
    p.text(
        area.center_bottom() - vec2(0., 11.),
        Align2::CENTER_CENTER,
        format!("{} {}   /   {:.2} spacing   /   {glow_name}", t.font_family, t.font_weight, t.line_spacing),
        FontId::proportional(11.5),
        Color32::from_white_alpha(190),
    );
    if !t.reduced_motion && ui.input(|i| i.focused && !i.viewport().minimized.unwrap_or(false)) {
        ui.ctx()
            .request_repaint_after(Duration::from_millis(if a.low_power { 67 } else { 33 }));
    }
}

/// Live preview card for the Mini player page.
pub fn mini_sample(ui: &mut Ui, settings: &Settings, preview_lyrics: bool) {
    let a = &settings.appearance;
    let t = &settings.typography;
    let m = &settings.mini;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 146.), Sense::hover());
    if !ui.is_rect_visible(area) {
        return;
    }
    let time = ui.input(|i| i.time) as f32;
    let p = ui.painter_at(area);
    let pal = palette(ui);
    let canvas_bg = if pal.dark {
        Color32::from_rgb(20, 23, 28)
    } else {
        Color32::from_rgb(228, 233, 238)
    };
    p.rect(
        area,
        12.,
        canvas_bg,
        Stroke::new(1.0_f32, pal.border),
        egui::StrokeKind::Inside,
    );
    let accent = preview_accent(settings);
    let card_w = (area.width() - 48.).min(290.);
    let card_h = 106.;
    let card = Rect::from_center_size(area.center_top() + vec2(0., 62.), vec2(card_w, card_h));
    draw_preview_backdrop(&p, card, 12., settings, accent, time);
    p.rect_stroke(
        card,
        12.,
        Stroke::new(1.0_f32, Color32::from_white_alpha(38)),
        egui::StrokeKind::Inside,
    );

    let show_lyrics = preview_lyrics;
    let art_w = if show_lyrics { card.width() * 0.38 } else { card.width() };
    let art_rect = Rect::from_min_size(card.min, vec2(art_w, card.height()));
    let c = art_rect.center() - vec2(0., 6.);
    let animated = a.animate_background && !a.low_power && !t.reduced_motion;
    match m.artwork_style {
        MiniArtworkStyle::Poster => {
            gradient(&p, art_rect.shrink(4.), accent);
        }
        MiniArtworkStyle::Framed => {
            let side = (art_w - 24.).min(54.);
            let r = Rect::from_center_size(c, vec2(side, side));
            gradient(&p, r, accent);
            p.rect_stroke(r, 6., Stroke::new(1.0_f32, Color32::from_white_alpha(60)), egui::StrokeKind::Inside);
        }
        MiniArtworkStyle::Vinyl => {
            let rad = (art_w * 0.34).min(27.);
            p.circle_filled(c, rad, Color32::from_gray(22));
            p.circle_stroke(c, rad * 0.72, Stroke::new(1.0_f32, Color32::from_white_alpha(45)));
            p.circle_filled(c, rad * 0.32, accent);
            let spin = if animated { time * 1.1 } else { 0.4 };
            p.circle_filled(c + vec2(spin.cos(), spin.sin()) * (rad * 0.62), 1.8, Color32::from_white_alpha(110));
            p.circle_filled(c, 2.8, Color32::from_gray(16));
        }
    }

    if show_lyrics {
        let lrect = Rect::from_min_max(
            pos2(art_rect.right() + 8., card.top() + 12.),
            pos2(card.right() - 10., card.bottom() - 24.),
        );
        let lp = p.with_clip_rect(lrect);
        let face = preview_face(&p, &t.font_family);
        let color = preview_text_color(settings, accent);
        let active_sz = ((t.mini_font_size as f32) * 0.62).clamp(10., 15.5);
        let (x, anchor) = match t.text_align {
            TextAlign::Left => (lrect.left(), Align2::LEFT_CENTER),
            TextAlign::Center => (lrect.center().x, Align2::CENTER_CENTER),
            TextAlign::Right => (lrect.right(), Align2::RIGHT_CENTER),
        };
        if m.show_surrounding_lines {
            lp.text(
                pos2(x, lrect.center().y - active_sz * 1.18),
                anchor,
                "Hold the silence",
                FontId::new(active_sz * 0.78, face.clone()),
                color.gamma_multiply(0.42),
            );
            lp.text(
                pos2(x, lrect.center().y + active_sz * 1.18),
                anchor,
                "Until the morning",
                FontId::new(active_sz * 0.78, face.clone()),
                color.gamma_multiply(0.42),
            );
        }
        draw_weighted_text(
            &lp,
            pos2(x, lrect.center().y),
            anchor,
            "Let the music play",
            FontId::new(active_sz, face),
            color,
            t.font_weight,
        );
    } else {
        p.text(
            pos2(card.left() + 12., card.bottom() - 28.),
            Align2::LEFT_CENTER,
            "Midnight Echo",
            FontId::proportional(12.),
            Color32::WHITE,
        );
        p.text(
            pos2(card.left() + 12., card.bottom() - 14.),
            Align2::LEFT_CENTER,
            "Sirenuse",
            FontId::proportional(10.5),
            Color32::from_white_alpha(180),
        );
    }

    if m.always_on_top {
        let badge = Rect::from_min_size(card.right_top() + vec2(-52., 8.), vec2(44., 16.));
        p.rect_filled(badge, 8., Color32::from_black_alpha(140));
        p.rect_stroke(badge, 8., Stroke::new(1.0_f32, selection_blue(ui)), egui::StrokeKind::Inside);
        p.text(
            badge.center(),
            Align2::CENTER_CENTER,
            "Pinned",
            FontId::proportional(9.5),
            Color32::WHITE,
        );
    }
    if m.show_progress_bar {
        let bar_y = card.bottom() - 6.;
        let bar_l = card.left() + 10.;
        let bar_r = card.right() - 10.;
        p.rect_filled(
            Rect::from_min_max(pos2(bar_l, bar_y), pos2(bar_r, bar_y + 2.5)),
            1.2,
            Color32::from_white_alpha(45),
        );
        p.rect_filled(
            Rect::from_min_max(pos2(bar_l, bar_y), pos2(bar_l + (bar_r - bar_l) * 0.58, bar_y + 2.5)),
            1.2,
            Color32::from_white_alpha(225),
        );
    }
    p.text(
        area.center_bottom() - vec2(0., 11.),
        Align2::CENTER_CENTER,
        format!(
            "{}   /   {} px text",
            if m.always_on_top { "Pinned on top" } else { "Normal window" },
            t.mini_font_size
        ),
        FontId::proportional(11.5),
        pal.muted,
    );
    if animated && m.artwork_style == MiniArtworkStyle::Vinyl && ui.input(|i| i.focused && !i.viewport().minimized.unwrap_or(false)) {
        ui.ctx()
            .request_repaint_after(Duration::from_millis(if a.low_power { 67 } else { 33 }));
    }
}

/// Small drawings of the mini player artwork styles.
pub fn mini_art(p: &egui::Painter, r: Rect, style: MiniArtworkStyle, ink: Color32) {
    let soft = ink.gamma_multiply(0.45);
    let c = r.center();
    match style {
        MiniArtworkStyle::Poster => {
            gradient(p, r.shrink2(vec2(6., 2.)), ink);
        }
        MiniArtworkStyle::Framed => {
            p.rect_stroke(r.shrink2(vec2(6., 2.)), 4., Stroke::new(1.1_f32, soft), egui::StrokeKind::Inside);
            p.rect_filled(Rect::from_center_size(c, vec2(22., 22.)), 4., ink);
        }
        MiniArtworkStyle::Vinyl => {
            p.circle_filled(c, 13., soft);
            p.circle_filled(c, 4.5, ink);
        }
    }
}

/// Lays items out in equal columns. `item` receives the column width.
pub fn grid(ui: &mut Ui, cols: usize, count: usize, mut item: impl FnMut(&mut Ui, usize, f32)) {
    let gap = ui.spacing().item_spacing.x;
    let w = ((ui.available_width() - gap * (cols - 1) as f32) / cols as f32).floor();
    for row in 0..count.div_ceil(cols) {
        ui.horizontal(|ui| {
            for i in row * cols..((row + 1) * cols).min(count) {
                item(ui, i, w);
            }
        });
    }
}

/// A selectable card with a small drawing on top and a name and hint below.
pub fn art_tile(
    ui: &mut Ui,
    width: f32,
    art_height: f32,
    title: &str,
    hint: &str,
    selected: bool,
    art: impl FnOnce(&egui::Painter, Rect, Color32),
) -> bool {
    let p = palette(ui);
    let hint_galley = (!hint.is_empty()).then(|| {
        ui.painter().layout(
            hint.to_owned(),
            FontId::proportional(11.),
            p.muted,
            width - 20.,
        )
    });
    let height =
        10. + art_height + 8. + 17. + hint_galley.as_ref().map_or(0., |g| g.size().y + 2.) + 10.;
    let (r, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, title)
    });
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if selected {
        selection_fill(ui)
    } else if response.hovered() {
        p.border
    } else {
        p.selection
    };
    let painter = ui.painter();
    painter.rect(
        r,
        10.,
        fill,
        Stroke::new(
            1.0_f32,
            if selected || response.has_focus() {
                selection_blue(ui)
            } else {
                p.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    let area = Rect::from_min_size(r.min + vec2(10., 10.), vec2(width - 20., art_height));
    art(painter, area, if selected { selection_blue(ui) } else { p.ink });
    let mut y = area.bottom() + 8.;
    painter.text(
        pos2(r.left() + 10., y),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(13.),
        p.ink,
    );
    y += 17.;
    if let Some(g) = hint_galley {
        painter.galley(pos2(r.left() + 10., y), g, p.muted);
    }
    response.clicked()
}

/// A four corner gradient, brightest at the top left.
pub fn gradient(p: &egui::Painter, r: Rect, color: Color32) {
    let mut mesh = egui::Mesh::default();
    let center = mesh.vertices.len() as u32;
    mesh.colored_vertex(r.center(), color.lerp_to_gamma(Color32::BLACK, 0.44));
    for (i, corner) in [
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
        r.right_top(),
    ]
    .iter()
    .enumerate()
    {
        let d = *corner - r.center();
        let sign = vec2(d.x.signum(), d.y.signum());
        for step in 0..=6 {
            let a = (i as f32 + step as f32 / 6.) * std::f32::consts::FRAC_PI_2;
            let pt = *corner + (vec2(a.cos(), a.sin()) - sign) * 7.;
            let shade = 0.56 * (pt.y - r.top()) / r.height() + 0.32 * (pt.x - r.left()) / r.width();
            mesh.colored_vertex(pt, color.lerp_to_gamma(Color32::BLACK, shade));
        }
    }
    for i in 1..=28 {
        mesh.add_triangle(center, i, i % 28 + 1);
    }
    p.add(egui::Shape::mesh(mesh));
}

pub fn bar(p: &egui::Painter, center: egui::Pos2, width: f32, color: Color32) {
    p.rect_filled(Rect::from_center_size(center, vec2(width, 4.)), 2., color);
}

/// Small drawings of the full screen layouts, in `stage_layout` order.
pub fn layout_art(p: &egui::Painter, r: Rect, index: u8, ink: Color32) {
    let soft = ink.gamma_multiply(0.45);
    let c = r.center();
    let cover = |center: egui::Pos2, size: f32, color: Color32| {
        p.rect_filled(Rect::from_center_size(center, vec2(size, size)), 4., color)
    };
    let lines = |x: f32, y: f32, w: f32, align_center: bool| {
        for (i, f) in [0.8, 1.0, 0.6].into_iter().enumerate() {
            let cx = if align_center { x } else { x + w * f / 2. };
            bar(
                p,
                pos2(cx, y + i as f32 * 8.),
                w * f,
                if i == 1 { ink } else { soft },
            );
        }
    };
    match index {
        0 => {
            cover(pos2(r.left() + 16., c.y), 26., soft);
            lines(r.left() + 40., c.y - 8., 40., false);
        }
        1 => {
            lines(r.left() + 6., c.y - 8., 40., false);
            cover(pos2(r.left() + 76., c.y), 26., soft);
        }
        2 => {
            gradient(
                p,
                Rect::from_min_size(r.left_top() + vec2(0., 2.), vec2(34., r.height() - 4.)),
                ink,
            );
            lines(r.left() + 44., c.y - 8., 36., false);
        }
        3 => lines(r.left() + 8., c.y - 8., 62., false),
        4 => {
            p.circle_filled(pos2(r.left() + 18., c.y), 13., soft);
            p.circle_filled(pos2(r.left() + 18., c.y), 4., ink);
            lines(r.left() + 40., c.y - 8., 40., false);
        }
        5 => {
            cover(pos2(c.x, r.top() + 7.), 12., soft);
            lines(c.x, r.top() + 20., 56., true);
        }
        _ => {
            cover(pos2(c.x, r.top() + 11.), 20., soft);
            bar(p, pos2(c.x, r.bottom() - 6.), 52., ink);
            bar(p, pos2(c.x, r.bottom() - 1.), 36., soft);
        }
    }
}

/// Small drawings of how lines move: slide, fade, flow, spring.
pub fn motion_art(p: &egui::Painter, r: Rect, index: u8, ink: Color32) {
    let soft = ink.gamma_multiply(0.4);
    let c = r.center();
    if index >= 4 {
        // Coordinates follow Aurora's 60 by 40 motion illustrations.
        let rect = |x: f32, y: f32, w: f32, h: f32, opacity: f32| {
            let origin = c - vec2(30., 20.);
            p.rect_filled(
                Rect::from_min_size(origin + vec2(x, y), vec2(w, h)),
                h / 2.,
                ink.gamma_multiply(opacity),
            );
        };
        match index {
            4 => rect(5., 15., 50., 10., 1.),
            5 | 9 => {
                rect(12., 4., 30., 3., 0.2);
                rect(8., 10., 38., 4., 0.4);
                rect(5., 17., 48., 7., 1.);
                rect(8., 28., 36., 4., 0.4);
                rect(12., 35., 28., 3., 0.2);
            }
            6 => {
                rect(0., 18., 8., 5., 0.2);
                rect(12., 17., 36., 6., 1.);
                rect(52., 18., 8., 5., 0.2);
                p.arrow(
                    c + vec2(10., 11.),
                    vec2(10., 0.),
                    Stroke::new(1.6_f32, soft),
                );
            }
            7 => {
                rect(2., 13., 56., 14., 0.12);
                rect(11., 17., 38., 6., 1.);
                rect(22., 25.5, 16., 2.5, 0.3);
            }
            8 => {
                let o = c - vec2(30., 20.);
                p.add(egui::Shape::convex_polygon(
                    vec![
                        o + vec2(10., 9.),
                        o + vec2(50., 9.),
                        o + vec2(46., 17.),
                        o + vec2(14., 17.),
                    ],
                    ink.gamma_multiply(0.3),
                    Stroke::NONE,
                ));
                rect(8., 19., 44., 7., 1.);
                rect(8., 22.2, 44., 0.8, 0.35);
            }
            10 => {
                rect(14., 5., 32., 3., 0.15);
                rect(4., 16., 12., 7., 1.);
                rect(18., 18., 11., 7., 0.7);
                rect(31., 21., 13., 7., 0.4);
                rect(46., 24.5, 10., 7., 0.15);
            }
            11 => {
                rect(6., 5., 26., 3., 0.25);
                rect(6., 14., 48., 8., 1.);
                rect(6., 28., 24., 3., 0.3);
            }
            _ => {}
        }
        return;
    }
    for i in -1i32..=1 {
        let y = c.y + i as f32 * 9.;
        let (dx, w, color) = match (index, i) {
            (0, 0) => (0., 56., ink),
            (0, _) => (4. * i as f32, 44., soft),
            (1, 0) => (0., 52., ink),
            (1, _) => (0., 40., ink.gamma_multiply(0.18)),
            (2, 0) => (-6., 58., ink),
            (2, _) => (6. * i as f32, 38., soft),
            (_, 0) => (0., 62., ink),
            (_, _) => (0., 34., soft),
        };
        bar(p, pos2(c.x + dx, y), w, color);
    }
    match index {
        0 => {
            p.arrow(
                pos2(r.right() - 10., c.y + 10.),
                vec2(8., 0.),
                Stroke::new(1.2_f32, soft),
            );
        }
        3 => {
            let points = (0..=24)
                .map(|i| {
                    let x = i as f32 / 24.;
                    c + vec2(42. + 10. * x, 9. - 18. * x - 3. * (x * 12.).sin())
                })
                .collect();
            p.add(egui::Shape::line(points, Stroke::new(1.5_f32, ink)));
        }
        _ => {}
    }
}

fn preview_face(p: &egui::Painter, family: &str) -> egui::FontFamily {
    let name = match family {
        "Spotify Mix" => "Outfit",
        "System" => "seguisb.ttf",
        _ => family,
    };
    let face = egui::FontFamily::Name(name.into());
    if p.ctx().fonts(|fonts| fonts.families().contains(&face)) {
        face
    } else {
        egui::FontFamily::Proportional
    }
}

pub fn font_art(p: &egui::Painter, r: Rect, family: &str, ink: Color32) {
    let face = preview_face(p, family);
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        "Aa",
        FontId::new(22., face),
        ink,
    );
}

/// Small drawings of the background styles.
pub fn backdrop_art(p: &egui::Painter, r: Rect, mode: BackdropMode, ink: Color32) {
    let tint = Color32::from_rgb(109, 59, 209);
    match mode {
        BackdropMode::LiquidColorWave => {
            let clip = p.with_clip_rect(r);
            clip.rect_filled(r, 6., Color32::from_gray(24));
            clip.circle_filled(r.center() - vec2(14., 3.), 14., tint.gamma_multiply(0.8));
            clip.circle_filled(
                r.center() + vec2(12., 4.),
                12.,
                Color32::from_rgb(56, 194, 166).gamma_multiply(0.7),
            );
        }
        BackdropMode::SpinningBlur => {
            p.rect_filled(r, 6., Color32::from_gray(24));
            for k in 1..4 {
                p.circle_stroke(
                    r.center(),
                    4. * k as f32,
                    Stroke::new(1.2_f32, ink.gamma_multiply(0.7 - 0.15 * k as f32)),
                );
            }
        }
        BackdropMode::StaticGradient => gradient(p, r, tint),
        BackdropMode::SolidDark => {
            p.rect_filled(r, 6., Color32::from_gray(14));
        }
    }
}

/// Circular arrow button for resetting the current page.
pub fn reset_button(ui: &mut Ui) -> bool {
    const TIP: &str = "Reset this page to default";
    let p = palette(ui);
    let (r, response) = ui.allocate_exact_size(vec2(32., 32.), Sense::click());
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(TIP);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, TIP));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(r, 9., p.selection);
    }
    let color = if response.hovered() { p.ink } else { p.muted };
    let stroke = Stroke::new(1.6_f32, color);
    let c = r.center();
    let points = (0..=32)
        .map(|k| {
            let angle = 2.8 - 5.15 * k as f32 / 32.;
            c + vec2(angle.cos(), angle.sin()) * 8.
        })
        .collect();
    ui.painter().add(egui::Shape::line(points, stroke));
    let tip = c - vec2(6., 5.5);
    ui.painter().add(egui::Shape::line(
        vec![tip - vec2(0., 5.), tip, tip + vec2(5., 0.)],
        stroke,
    ));
    response.clicked()
}

/// Compact header button shown when a newer stable release is available.
pub fn update_button(ui: &mut Ui) -> bool {
    const TIP: &str = "Update available";
    let p = palette(ui);
    let (r, response) = ui.allocate_exact_size(vec2(32., 32.), Sense::click());
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(TIP);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, TIP));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(r, 9., p.selection);
    }
    let color = if response.hovered() { p.ink } else { p.muted };
    let stroke = Stroke::new(1.6_f32, color);
    let c = r.center();
    let painter = ui.painter();
    painter.line_segment([c + vec2(0., -7.), c + vec2(0., 2.)], stroke);
    painter.add(egui::Shape::line(
        vec![c + vec2(-4., -2.), c + vec2(0., 2.), c + vec2(4., -2.)],
        stroke,
    ));
    painter.add(egui::Shape::line(
        vec![
            c + vec2(-6.5, 3.),
            c + vec2(-6.5, 6.5),
            c + vec2(6.5, 6.5),
            c + vec2(6.5, 3.),
        ],
        stroke,
    ));
    painter.circle_filled(r.right_top() + vec2(-6.5, 6.5), 3.5, selection_blue(ui));
    response.clicked()
}
