use super::*;
use egui::{Align2, FontId, Rect, Sense, Ui, pos2, vec2};

pub const PAGES: [(&str, &str, &str); 9] = [
    (
        "Styles",
        "Styles",
        "Choose a look, then adjust the background and colors.",
    ),
    (
        "Full screen",
        "Full screen",
        "Set up the lyrics player and choose what happens in games and videos.",
    ),
    (
        "Text",
        "Text",
        "Change the font, size and alignment of your lyrics.",
    ),
    (
        "Effects",
        "Effects",
        "Choose how lyrics move as the song plays.",
    ),
    (
        "Lyrics",
        "Lyrics",
        "Fix the timing, reload a song or open a lyrics file.",
    ),
    (
        "Sources",
        "Lyric sources",
        "Choose where to look when a song has no lyrics.",
    ),
    (
        "Island",
        "Island",
        "Choose where the lyrics appear and how the player opens.",
    ),
    (
        "Advanced",
        "Advanced",
        "Adjust the island dimensions, response times and performance.",
    ),
    (
        "General",
        "General",
        "Manage startup, music apps and audio.",
    ),
];

fn palette(ui: &Ui) -> Palette {
    Palette::new(ui.visuals().dark_mode)
}
fn green(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(31, 212, 109)
    } else {
        Color32::from_rgb(0, 130, 68)
    }
}

pub fn group(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) {
    let p = palette(ui);
    ui.add_space(5.);
    ui.label(RichText::new(title).strong().size(13.).color(p.muted));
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
        p.surface.lerp_to_gamma(green(ui), 0.15)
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
                green(ui)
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
    let (r, response) = ui.allocate_exact_size(
        vec2(
            ui.available_width(),
            ((ui.max_rect().height() - 32.) / 9.).clamp(44., 56.),
        ),
        Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label)
    });
    let painter = ui.painter();
    if selected || response.hovered() || response.has_focus() {
        painter.rect_filled(r, 10., if selected { p.selection } else { p.card });
    }
    if selected {
        painter.rect_filled(
            Rect::from_center_size(r.left_center(), vec2(3., 17.)),
            2.,
            p.ink,
        );
    }
    let color = if selected || response.hovered() {
        p.ink
    } else {
        p.muted
    };
    let c = r.center() - vec2(0., 10.);
    let stroke = Stroke::new(1.55_f32, color);
    let line = |x, y, u, v| {
        painter.line_segment([c + vec2(x, y), c + vec2(u, v)], stroke);
    };
    match [0, 8, 7, 1, 2, 3, 4, 5, 99][index.min(8)] {
        0 => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(21., 12.)),
                6.,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.circle_filled(c - vec2(4., 0.), 2., color);
        }
        1 => {
            for (i, h) in [3., 6., 9., 4., 2.].into_iter().enumerate() {
                let x = i as f32 * 4. - 8.;
                line(x, -h, x, h);
            }
        }
        2 => {
            for y in [-6., -1., 4.] {
                line(-9., y, -1., y);
            }
            line(5., 5., 5., -5.);
            line(5., -5., 10., -6.);
            painter.circle_filled(c + vec2(2., 5.), 3., color);
        }
        3 => {
            for y in [-6., 0., 6.] {
                painter.circle_stroke(c + vec2(-7., y), 1., stroke);
                line(-2., y, 8., y);
            }
        }
        4 => {
            painter.add(egui::Shape::closed_line(
                [(-6., -8.), (8., 2.), (1., 3.), (-3., 9.)]
                    .map(|(x, y)| c + vec2(x, y))
                    .to_vec(),
                stroke,
            ));
        }
        5 => {
            for (x, y) in [(-4., -6.), (4., 0.), (-2., 6.)] {
                line(-9., y, 9., y);
                painter.circle_filled(c + vec2(x, y), 2.6, color);
            }
        }
        8 => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(22., 15.)),
                3.,
                stroke,
                egui::StrokeKind::Inside,
            );
            line(-3., -7., -3., 7.);
            line(1., -2., 7., -2.);
            line(1., 2., 6., 2.);
        }
        7 => {
            line(-8., -7., 8., -7.);
            line(0., -7., 0., 8.);
            line(-4., 8., 4., 8.);
            line(-8., -7., -8., -3.);
            line(8., -7., 8., -3.);
        }
        _ => {
            painter.rect_stroke(
                Rect::from_center_size(c - vec2(0., 2.), vec2(20., 14.)),
                3.,
                stroke,
                egui::StrokeKind::Inside,
            );
            line(0., 5., 0., 8.);
            line(-5., 8., 5., 8.);
        }
    }
    painter.text(
        r.center_bottom() - vec2(0., 13.),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.),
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
    let fill = Color32::from_gray(if p.dark { 87 } else { 142 }).lerp_to_gamma(green(ui), t);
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
                                green(ui)
                            } else {
                                palette(ui).border
                            },
                        ))
                        .fill(if *value == v {
                            palette(ui).surface.lerp_to_gamma(green(ui), 0.13)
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
                    green(ui)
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

pub fn sample(ui: &mut Ui, settings: &Settings) {
    let a = &settings.appearance;
    let t = &settings.typography;
    // Keep the slider in place while the text changes size.
    let h = (a.pill_height as f32)
        .max(t.font_size * 1.5 + 16.)
        .clamp(48., 80.);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 124.), Sense::hover());
    if !ui.is_rect_visible(area) {
        return;
    }
    let time = ui.input(|i| i.time) as f32;
    let phase = if t.reduced_motion {
        1.
    } else {
        (time / 3.6).fract()
    };
    let p = ui.painter_at(area);
    let accent = match a.accent {
        AccentMode::Custom([r, g, b]) => Color32::from_rgb(r, g, b),
        _ => Color32::from_rgb(56, 194, 166),
    };
    p.rect_filled(
        area,
        11.,
        if ui.visuals().dark_mode {
            Color32::from_gray(83)
        } else {
            Color32::from_gray(197)
        },
    );
    let w = (a.pill_width as f32).min(area.width() - 36.);
    let r = Rect::from_center_size(
        area.center_top()
            + vec2(
                0.,
                if a.attached && !settings.behavior.floating {
                    h / 2.
                } else {
                    48.
                },
            ),
        vec2(w, h),
    );
    let bg_time = if a.animate_background && !a.low_power && !t.reduced_motion {
        time
    } else {
        0.
    };
    let intensity = match a.backdrop {
        BackdropMode::SolidDark => 0.,
        BackdropMode::SpinningBlur => 0.35 + 0.1 * (bg_time * std::f32::consts::TAU / 120.).sin(),
        BackdropMode::LiquidColorWave => {
            0.25 + 0.08 * (bg_time * std::f32::consts::TAU / 36.).sin()
        }
        BackdropMode::StaticGradient => 0.28,
    };
    let bg = Color32::from_gray(12)
        .lerp_to_gamma(accent, intensity * (1. - a.darkening))
        .gamma_multiply(a.opacity);
    island(
        &p,
        r,
        a.attached && !settings.behavior.floating,
        (a.pill_radius as f32).min(h / 2.),
        bg,
    );
    let mut content = r.shrink2(vec2(14., 0.));
    if a.show_cover_art {
        let d = (a.cover_art_size as f32).min(h - 16.);
        let art = Rect::from_center_size(content.left_center() + vec2(d / 2., 0.), vec2(d, d));
        p.rect_filled(art, 5., accent);
        p.circle_filled(art.center(), d * 0.34, Color32::from_gray(35));
        p.circle_filled(art.center(), d * 0.11, accent);
        content.min.x += d + 8.;
    }
    if a.show_waveform {
        for i in 0..4 {
            let bar = content.right_center() - vec2(5. * i as f32, 0.);
            p.rect_filled(
                Rect::from_center_size(bar, vec2(3., 11. + 7. * (time * 6. + i as f32 * 2.).sin())),
                2.,
                Color32::WHITE,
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
    let size = t
        .font_size
        .min(if sub.is_empty() { h * 0.65 } else { h * 0.43 })
        .min(content.width() / 10.);
    let color = match t.text_color {
        TextColorMode::White => Color32::WHITE,
        TextColorMode::AccentTint => accent.lerp_to_gamma(Color32::WHITE, 0.65),
        TextColorMode::AlbumGradient => accent,
    };
    let font = FontId::new(size, preview_face(&p, &t.font_family));
    let measured = p.layout_no_wrap(line.into(), font.clone(), color).size().x;
    let size = size * (content.width() / measured.max(1.)).min(1.);
    let font = FontId::new(size, font.family);
    let width = p.layout_no_wrap(line.into(), font.clone(), color).size().x;
    let (mut x, anchor) = match t.text_align {
        TextAlign::Left => (content.left(), Align2::LEFT_CENTER),
        TextAlign::Center => (content.center().x - width / 2., Align2::CENTER_CENTER),
        TextAlign::Right => (content.right() - width, Align2::RIGHT_CENTER),
    };
    let sub_x = match t.text_align {
        TextAlign::Left => content.left(),
        TextAlign::Right => content.right(),
        TextAlign::Center => content.center().x,
    };
    let y = content.center().y - if sub.is_empty() { 0. } else { size * 0.43 };
    let count = line.split_whitespace().count() as f32;
    for (i, word) in line.split_whitespace().enumerate() {
        use WordAnimation::*;
        let progress = if t.word_by_word {
            (phase * count - i as f32).clamp(0., 1.)
        } else {
            1.
        };
        let pulse = (progress * std::f32::consts::PI).sin();
        let dy = match t.word_animation {
            _ if t.reduced_motion => 0.,
            Rise => size * 0.12 * (1. - progress),
            Bounce => -size * 0.15 * pulse,
            Wave => size * 0.1 * (progress * std::f32::consts::TAU).sin(),
            _ => 0.,
        };
        let pos = pos2(x, y + dy);
        let advance = p
            .layout_no_wrap(format!("{word} "), font.clone(), color)
            .size()
            .x;
        if t.glow > 0 && pulse > 0. {
            for i in 0..8 {
                let angle = i as f32 * std::f32::consts::FRAC_PI_4;
                let offset = vec2(angle.cos(), angle.sin()) * (1. + t.glow as f32);
                p.text(
                    pos + offset,
                    Align2::LEFT_CENTER,
                    word,
                    font.clone(),
                    color.gamma_multiply(pulse * 0.04 * t.glow as f32),
                );
            }
        }
        let scale = if !t.reduced_motion && t.word_animation == Pop {
            1. + 0.1 * pulse
        } else {
            1.
        };
        let dim = if t.word_animation == Focus {
            0.55
        } else {
            0.72
        };
        p.text(
            pos,
            Align2::LEFT_CENTER,
            word,
            font.clone(),
            color.gamma_multiply(dim),
        );
        let fraction = if t.word_animation == Typewriter {
            (progress * word.len() as f32).ceil() / word.len() as f32
        } else {
            progress
        };
        let mut clip = content;
        clip.max.x = x + advance * fraction;
        p.with_clip_rect(clip).text(
            pos,
            Align2::LEFT_CENTER,
            word,
            FontId::new(size * scale, font.family.clone()),
            color,
        );
        x += advance;
    }
    if !sub.is_empty() {
        p.text(
            pos2(sub_x, content.center().y + size * 0.55),
            anchor,
            sub,
            FontId::proportional(size * 0.69),
            Color32::from_white_alpha(166),
        );
    }
    p.text(
        area.center_bottom() - vec2(0., 15.),
        Align2::CENTER_CENTER,
        format!(
            "{}   /   {:.0} px text",
            if settings.behavior.floating {
                "Floating pill"
            } else if a.attached {
                "Top center notch"
            } else {
                "Top center pill"
            },
            t.font_size
        ),
        FontId::proportional(12.),
        if ui.visuals().dark_mode {
            Color32::WHITE
        } else {
            Color32::from_gray(30)
        },
    );
    if !t.reduced_motion && ui.input(|i| i.focused && !i.viewport().minimized.unwrap_or(false)) {
        ui.ctx()
            .request_repaint_after(Duration::from_millis(if a.low_power { 67 } else { 33 }));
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
        p.surface.lerp_to_gamma(green(ui), 0.15)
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
                green(ui)
            } else {
                p.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    let area = Rect::from_min_size(r.min + vec2(10., 10.), vec2(width - 20., art_height));
    art(painter, area, if selected { green(ui) } else { p.ink });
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
