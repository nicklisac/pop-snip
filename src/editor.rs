use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use chrono::Local;
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, TextureHandle,
    TextureOptions, Vec2,
};

use crate::annotation::{encode_png, flatten_to_rgba, Annotation, Tool};
use crate::capture::{capture_all_outputs, CaptureMode, SnipImage};
use crate::clipboard::copy_png_to_clipboard;
use crate::overlay::select_region;
use crate::theme::CosmicTheme;
use crate::window_control;

const PALETTE: &[(Color32, [u8; 4], &str)] = &[
    (
        Color32::from_rgb(252, 130, 251),
        [252, 130, 251, 255],
        "Fuchsia",
    ),
    (
        Color32::from_rgb(255, 107, 107),
        [255, 107, 107, 255],
        "Red",
    ),
    (
        Color32::from_rgb(250, 204, 21),
        [250, 204, 21, 255],
        "Yellow",
    ),
    (
        Color32::from_rgb(94, 219, 140),
        [94, 219, 140, 255],
        "Green",
    ),
    (Color32::from_rgb(99, 208, 223), [99, 208, 223, 255], "Cyan"),
    (
        Color32::from_rgb(255, 255, 255),
        [255, 255, 255, 255],
        "White",
    ),
];

const DELAYS: &[(u64, &str, &str)] = &[
    (0, "0s", "No delay"),
    (3, "3s", "3s delay"),
    (5, "5s", "5s delay"),
    (10, "10s", "10s delay"),
];

const SIZES: &[(f32, &str, &str)] = &[
    (2.5, "S", "Small"),
    (4.5, "M", "Medium"),
    (8.0, "L", "Large"),
];

enum BgEvent {
    SnipFinished(Result<Option<SnipImage>, String>),
    Saved(Result<PathBuf, String>),
}

pub struct SnipApp {
    theme: CosmicTheme,
    mode: CaptureMode,
    delay_secs: u64,

    /// Current base snip (unmodified pixels).
    snip: Option<SnipImage>,
    /// Current flattened RGBA8 pixels (base + annotations).
    flattened_rgba: Vec<u8>,
    texture: Option<TextureHandle>,

    /// Markup state.
    tool: Tool,
    color_idx: usize,
    stroke_size: f32,
    annotations: Vec<Annotation>,
    active_annotation: Option<Annotation>,

    /// Background save coordination.
    capturing: bool,
    tx: Sender<BgEvent>,
    rx: Receiver<BgEvent>,

    /// Status message + timestamp.
    status: String,
    status_at: Instant,

    /// Keeps COSMIC's native frosted glass backdrop blur alive for the window lifetime.
    _frosted: Option<window_control::FrostedHandle>,
}

impl SnipApp {
    pub fn new(
        initial_snip: Option<SnipImage>,
        initial_delay: u64,
        theme: CosmicTheme,
        frosted: Option<window_control::FrostedHandle>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            theme,
            mode: CaptureMode::Image,
            delay_secs: initial_delay,
            snip: None,
            flattened_rgba: Vec::new(),
            texture: None,
            tool: Tool::Pen,
            color_idx: 0,
            stroke_size: 4.5,
            annotations: Vec::new(),
            active_annotation: None,
            capturing: false,
            tx,
            rx,
            status: "Ready — press Ctrl+N for a new snip".to_string(),
            status_at: Instant::now(),
            _frosted: frosted,
        };

        if let Some(img) = initial_snip {
            app.load_snip(img, None);
        }
        app
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_at = Instant::now();
    }

    fn load_snip(&mut self, img: SnipImage, ctx: Option<&egui::Context>) {
        self.annotations.clear();
        self.active_annotation = None;
        self.flattened_rgba = img.rgba.clone();
        self.snip = Some(img);
        self.texture = None;
        if let Some(ctx) = ctx {
            self.rebuild_texture(ctx);
        }
        self.copy_current_to_clipboard();
    }

    fn rebuild_flattened(&mut self, ctx: &egui::Context) {
        let Some(snip) = &self.snip else {
            return;
        };
        match flatten_to_rgba(snip.width, snip.height, &snip.rgba, &self.annotations) {
            Ok(rgba) => {
                self.flattened_rgba = rgba;
                self.rebuild_texture(ctx);
            }
            Err(e) => self.set_status(format!("Render error: {e}")),
        }
    }

    fn rebuild_texture(&mut self, ctx: &egui::Context) {
        let Some(snip) = &self.snip else {
            return;
        };
        let color_img = ColorImage::from_rgba_unmultiplied(
            [snip.width as usize, snip.height as usize],
            &self.flattened_rgba,
        );
        self.texture = Some(ctx.load_texture("snip-canvas", color_img, TextureOptions::LINEAR));
    }

    fn copy_current_to_clipboard(&mut self) {
        let Some(snip) = &self.snip else {
            return;
        };
        match encode_png(snip.width, snip.height, &self.flattened_rgba) {
            Ok(png) => match copy_png_to_clipboard(&png) {
                Ok(()) => self.set_status("Copied to clipboard"),
                Err(e) => self.set_status(format!("Clipboard error: {e}")),
            },
            Err(e) => self.set_status(format!("PNG encode error: {e}")),
        }
    }

    fn save_current_to_file(&mut self, ctx: &egui::Context) {
        let Some(snip) = &self.snip else {
            return;
        };
        let png = match encode_png(snip.width, snip.height, &self.flattened_rgba) {
            Ok(p) => p,
            Err(e) => {
                self.set_status(format!("PNG encode error: {e}"));
                return;
            }
        };

        let tx = self.tx.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let default_dir = dirs::picture_dir()
                .map(|p| p.join("Screenshots"))
                .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")));

            let filename = format!("Snip_{}.png", Local::now().format("%Y-%m-%d_%H-%M-%S"));
            let picked = rfd::FileDialog::new()
                .set_directory(&default_dir)
                .set_file_name(&filename)
                .add_filter("PNG Image", &["png"])
                .save_file();

            if let Some(mut path) = picked {
                if path.extension().is_none() {
                    path.set_extension("png");
                }
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let res = std::fs::write(&path, &png)
                    .map(|_| path)
                    .map_err(|e| e.to_string());
                let _ = tx.send(BgEvent::Saved(res));
            }
            // Wake the UI so "Saved …" / "Save failed …" shows without needing a mouse move.
            repaint_ctx.request_repaint();
        });
    }

    fn trigger_new_snip(&mut self, ctx: &egui::Context) {
        if self.capturing {
            return;
        }
        if self.mode == CaptureMode::Video {
            self.set_status("Video recording is planned for v0.2 — switch to Image to snip");
            return;
        }

        self.capturing = true;
        let delay = self.delay_secs;
        let accent_bgra = self.theme.accent_bgra();
        let tx = self.tx.clone();
        let repaint_ctx = ctx.clone();

        // Minimize via both winit and COSMIC's native toplevel manager so the window
        // disappears cleanly while keeping its exact floating/tiled state & position.
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));

        std::thread::spawn(move || {
            let _ = window_control::minimize_pop_snip();

            // Give COSMIC time to finish minimizing the window, plus any user delay.
            let wait = Duration::from_millis(260) + Duration::from_secs(delay);
            std::thread::sleep(wait);

            let res = capture_all_outputs()
                .and_then(|outputs| select_region(outputs, accent_bgra))
                .map_err(|e| format!("{e:#}"));

            let _ = tx.send(BgEvent::SnipFinished(res));

            // Restore & focus the exact same window right where the user left it.
            let _ = window_control::restore_pop_snip();
            repaint_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            repaint_ctx.request_repaint();
        });
    }

    fn undo(&mut self, ctx: &egui::Context) {
        if self.annotations.pop().is_some() {
            self.rebuild_flattened(ctx);
            self.copy_current_to_clipboard();
        }
    }

    fn poll_bg_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                BgEvent::SnipFinished(res) => {
                    self.capturing = false;
                    match res {
                        Ok(Some(img)) => self.load_snip(img, Some(ctx)),
                        Ok(None) => self.set_status("Snip cancelled"),
                        Err(e) => self.set_status(format!("Capture failed: {e}")),
                    }
                }
                BgEvent::Saved(res) => match res {
                    Ok(path) => {
                        let name = path
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string());
                        self.set_status(format!("Saved {name}"));
                    }
                    Err(e) => self.set_status(format!("Save failed: {e}")),
                },
            }
        }
    }

    /// Render a COSMIC primary accent pill button.
    fn accent_pill_button(&self, ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
        let btn = egui::Button::new(RichText::new(label).strong().color(self.theme.on_accent))
            .fill(self.theme.accent)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(14));
        ui.add_enabled(enabled, btn)
    }

    /// Render a subtle COSMIC vertical divider inside the toolbar.
    fn vdivider(&self, ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(1.0, 20.0), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, self.theme.divider);
    }

    /// Compact COSMIC dropdown color swatch button that opens a swatch tray and closes on pick.
    fn color_picker_dropdown(&mut self, ui: &mut egui::Ui) {
        let popup_id = ui.make_persistent_id("color_picker_popup");
        let (cur_color, _, cur_name) = PALETTE[self.color_idx];

        let (rect, resp) = ui.allocate_exact_size(Vec2::new(36.0, 26.0), Sense::click());
        let bg = if resp.hovered() || ui.memory(|m| m.is_popup_open(popup_id)) {
            self.theme.component_hover
        } else {
            self.theme.component_bg
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(self.theme.radius_s), bg);

        // Current color dot on the left
        let dot_center = Pos2::new(rect.min.x + 13.0, rect.center().y);
        ui.painter().circle_filled(dot_center, 6.5, cur_color);
        ui.painter()
            .circle_stroke(dot_center, 6.5, Stroke::new(1.0_f32, self.theme.divider));

        // Small downward caret on the right
        let cx = rect.max.x - 9.0;
        let cy = rect.center().y;
        let caret = Stroke::new(1.4_f32, self.theme.text_muted);
        ui.painter().line_segment(
            [Pos2::new(cx - 3.0, cy - 1.5), Pos2::new(cx, cy + 2.0)],
            caret,
        );
        ui.painter().line_segment(
            [Pos2::new(cx, cy + 2.0), Pos2::new(cx + 3.0, cy - 1.5)],
            caret,
        );

        let resp = resp.on_hover_text(format!("Color: {cur_name}"));
        if resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(popup_id));
        }

        let accent = self.theme.accent;
        let mut picked = None;
        egui::popup_below_widget(
            ui,
            popup_id,
            &resp,
            egui::PopupCloseBehavior::CloseOnClick,
            |ui| {
                ui.set_min_width(148.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (idx, &(c, _, name)) in PALETTE.iter().enumerate() {
                        let selected = self.color_idx == idx;
                        let (r, sw_resp) =
                            ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                        let center = r.center();
                        ui.painter().circle_filled(center, 7.5, c);
                        if selected {
                            ui.painter()
                                .circle_stroke(center, 9.5, Stroke::new(2.0_f32, accent));
                        }
                        if sw_resp.on_hover_text(name).clicked() {
                            picked = Some(idx);
                        }
                    }
                });
            },
        );
        if let Some(idx) = picked {
            self.color_idx = idx;
            ui.memory_mut(|m| m.close_popup());
        }
    }

    fn draw_live_preview(&self, painter: &egui::Painter, img_rect: Rect, img_w: f32, img_h: f32) {
        let Some(ann) = &self.active_annotation else {
            return;
        };
        let scale_x = img_rect.width() / img_w;
        let scale_y = img_rect.height() / img_h;
        let to_screen = |p: (f32, f32)| -> Pos2 {
            Pos2::new(
                img_rect.min.x + p.0 * scale_x,
                img_rect.min.y + p.1 * scale_y,
            )
        };

        match ann {
            Annotation::Freehand {
                points,
                color,
                width,
                is_highlighter,
            } => {
                if points.len() < 2 {
                    return;
                }
                let a = if *is_highlighter { 100 } else { color[3] };
                let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], a);
                let stroke = Stroke::new((*width * scale_x).max(1.5), c);
                let pts: Vec<Pos2> = points.iter().map(|&p| to_screen(p)).collect();
                painter.add(egui::Shape::line(pts, stroke));
            }
            Annotation::Rect {
                start,
                end,
                color,
                width,
            } => {
                let p0 = to_screen(*start);
                let p1 = to_screen(*end);
                let rect = Rect::from_two_pos(p0, p1);
                let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
                painter.rect_stroke(
                    rect,
                    0.0,
                    Stroke::new((*width * scale_x).max(1.5), c),
                    egui::StrokeKind::Middle,
                );
            }
            Annotation::Arrow {
                start,
                end,
                color,
                width,
            } => {
                let p0 = to_screen(*start);
                let p1 = to_screen(*end);
                let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
                let sw = (*width * scale_x).max(1.5);
                let stroke = Stroke::new(sw, c);
                painter.line_segment([p0, p1], stroke);

                let dx = p1.x - p0.x;
                let dy = p1.y - p0.y;
                let len = (dx * dx + dy * dy).sqrt();
                if len > 4.0 {
                    let head = (sw * 4.5).clamp(10.0, len * 0.45);
                    let ang = dy.atan2(dx);
                    let spread = 0.48_f32;
                    let left = Pos2::new(
                        p1.x - head * (ang - spread).cos(),
                        p1.y - head * (ang - spread).sin(),
                    );
                    let right = Pos2::new(
                        p1.x - head * (ang + spread).cos(),
                        p1.y - head * (ang + spread).sin(),
                    );
                    painter.line_segment([left, p1], stroke);
                    painter.line_segment([right, p1], stroke);
                }
            }
        }
    }
}

impl eframe::App for SnipApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.theme.frosted_windows {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            self.theme.bg.to_normalized_gamma_f32()
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_bg_events(ctx);

        if self.snip.is_some() && self.texture.is_none() {
            self.rebuild_texture(ctx);
        }

        // Keyboard shortcuts
        let trigger_new = ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::N));
        let trigger_undo = ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Z));
        let trigger_copy = ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::C));
        let trigger_save = ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::S));

        if trigger_new {
            self.trigger_new_snip(ctx);
        }
        if trigger_undo {
            self.undo(ctx);
        }
        if trigger_copy {
            self.copy_current_to_clipboard();
        }
        if trigger_save {
            self.save_current_to_file(ctx);
        }

        let has_snip = self.snip.is_some();

        // COSMIC-style primary header toolbar (compact dropdown pickers so narrow windows stay clean)
        egui::TopBottomPanel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(self.theme.header_bg)
                    .stroke(Stroke::new(1.0_f32, self.theme.divider))
                    .inner_margin(egui::Margin::symmetric(10, 7)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;

                    // + New primary COSMIC accent pill
                    if self
                        .accent_pill_button(ui, " + New ", !self.capturing)
                        .on_hover_text("Start a new snip (Ctrl+N)")
                        .clicked()
                    {
                        self.trigger_new_snip(ctx);
                    }

                    // Mode dropdown (Image / Video)
                    let mode_label = match self.mode {
                        CaptureMode::Image => "Image",
                        CaptureMode::Video => "Video",
                    };
                    egui::ComboBox::from_id_salt("mode_combo")
                        .selected_text(mode_label)
                        .width(64.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.mode, CaptureMode::Image, "Image");
                            ui.selectable_value(&mut self.mode, CaptureMode::Video, "Video (soon)");
                        });

                    // Delay dropdown (0s / 3s / 5s / 10s)
                    let current_delay_short = DELAYS
                        .iter()
                        .find(|(s, _, _)| *s == self.delay_secs)
                        .map(|(_, short, _)| *short)
                        .unwrap_or("0s");
                    egui::ComboBox::from_id_salt("delay_combo")
                        .selected_text(current_delay_short)
                        .width(46.0)
                        .show_ui(ui, |ui| {
                            for &(secs, _, full) in DELAYS {
                                ui.selectable_value(&mut self.delay_secs, secs, full);
                            }
                        });

                    // Compact markup pickers (shown when a snip is open)
                    if has_snip {
                        self.vdivider(ui);

                        // Tool picker dropdown
                        let tool_label = match self.tool {
                            Tool::Pen => "Pen",
                            Tool::Highlighter => "Highlight",
                            Tool::Rect => "Box",
                            Tool::Arrow => "Arrow",
                        };
                        egui::ComboBox::from_id_salt("tool_combo")
                            .selected_text(tool_label)
                            .width(74.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.tool, Tool::Pen, "Pen");
                                ui.selectable_value(&mut self.tool, Tool::Highlighter, "Highlight");
                                ui.selectable_value(&mut self.tool, Tool::Rect, "Box");
                                ui.selectable_value(&mut self.tool, Tool::Arrow, "Arrow");
                            });

                        // Expandable color swatch picker (closes automatically on select)
                        self.color_picker_dropdown(ui);

                        // Brush size dropdown
                        let size_short = SIZES
                            .iter()
                            .find(|(v, _, _)| (self.stroke_size - *v).abs() < 0.5)
                            .map(|(_, short, _)| *short)
                            .unwrap_or("M");
                        egui::ComboBox::from_id_salt("size_combo")
                            .selected_text(size_short)
                            .width(40.0)
                            .show_ui(ui, |ui| {
                                for &(val, _, full) in SIZES {
                                    ui.selectable_value(&mut self.stroke_size, val, full);
                                }
                            });

                        if ui
                            .add_enabled(
                                !self.annotations.is_empty(),
                                egui::Button::new("Undo")
                                    .corner_radius(CornerRadius::same(self.theme.radius_s)),
                            )
                            .on_hover_text("Undo last markup (Ctrl+Z)")
                            .clicked()
                        {
                            self.undo(ctx);
                        }
                    }

                    // Right-aligned Copy & Save
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let r = CornerRadius::same(self.theme.radius_s);
                        if ui
                            .add_enabled(has_snip, egui::Button::new("Save").corner_radius(r))
                            .on_hover_text("Save as PNG (Ctrl+S)")
                            .clicked()
                        {
                            self.save_current_to_file(ctx);
                        }
                        if ui
                            .add_enabled(has_snip, egui::Button::new("Copy").corner_radius(r))
                            .on_hover_text("Copy to clipboard (Ctrl+C)")
                            .clicked()
                        {
                            self.copy_current_to_clipboard();
                        }
                    });
                });
            });

        // Subtle COSMIC bottom status bar
        egui::TopBottomPanel::bottom("statusbar")
            .frame(
                egui::Frame::new()
                    .fill(self.theme.header_bg)
                    .stroke(Stroke::new(1.0_f32, self.theme.divider))
                    .inner_margin(egui::Margin::symmetric(12, 5)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(snip) = &self.snip {
                        ui.label(
                            RichText::new(format!("{} × {} px", snip.width, snip.height))
                                .small()
                                .color(self.theme.text_muted),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let fresh = self.status_at.elapsed() < Duration::from_secs(4);
                        let color = if fresh {
                            self.theme.accent
                        } else {
                            self.theme.text_muted
                        };
                        ui.label(RichText::new(&self.status).small().color(color));
                    });
                });
            });

        // Main canvas area
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(self.theme.canvas_bg)
                    .inner_margin(egui::Margin::same(18)),
            )
            .show(ctx, |ui| {
                let Some(snip) = &self.snip else {
                    // Clean COSMIC rounded empty-state card
                    let avail = ui.available_size();
                    let (outer, _) = ui.allocate_exact_size(avail, Sense::hover());
                    let card_rect = Rect::from_center_size(outer.center(), Vec2::new(380.0, 170.0));

                    ui.scope_builder(egui::UiBuilder::new().max_rect(card_rect), |ui| {
                        egui::Frame::new()
                            .fill(self.theme.primary_bg)
                            .stroke(Stroke::new(1.0_f32, self.theme.divider))
                            .corner_radius(CornerRadius::same(self.theme.radius_m + 2))
                            .inner_margin(egui::Margin::same(24))
                            .show(ui, |ui| {
                                ui.set_min_size(Vec2::new(330.0, 120.0));
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new("Pop Snip")
                                            .size(21.0)
                                            .strong()
                                            .color(self.theme.text),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(
                                            "Capture a region, mark it up, and paste anywhere.",
                                        )
                                        .color(self.theme.text_muted),
                                    );
                                    ui.add_space(16.0);
                                    if self
                                        .accent_pill_button(ui, "  + New Snip  ", !self.capturing)
                                        .clicked()
                                    {
                                        self.trigger_new_snip(ctx);
                                    }
                                });
                            });
                    });
                    return;
                };

                let img_w = snip.width as f32;
                let img_h = snip.height as f32;

                let avail = ui.available_size();
                let scale = (avail.x / img_w).min(avail.y / img_h).min(1.0);
                let disp_size = Vec2::new(img_w * scale, img_h * scale);

                let (outer_rect, _) = ui.allocate_exact_size(avail, Sense::hover());
                let img_rect = Rect::from_center_size(outer_rect.center(), disp_size);

                // Subtle COSMIC card backdrop around the snipped image
                ui.painter().rect_filled(
                    img_rect.expand(4.0),
                    CornerRadius::same(self.theme.radius_s),
                    self.theme.primary_bg,
                );
                ui.painter().rect_stroke(
                    img_rect.expand(4.0),
                    CornerRadius::same(self.theme.radius_s),
                    Stroke::new(1.0_f32, self.theme.divider),
                    egui::StrokeKind::Outside,
                );

                // Draw image texture
                if let Some(tex) = &self.texture {
                    ui.painter().image(
                        tex.id(),
                        img_rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }

                // Interactive drawing surface over the image rect
                let resp = ui.interact(img_rect, ui.id().with("canvas_draw"), Sense::drag());

                let to_img = |pos: Pos2| -> (f32, f32) {
                    let x = ((pos.x - img_rect.min.x) / img_rect.width() * img_w).clamp(0.0, img_w);
                    let y =
                        ((pos.y - img_rect.min.y) / img_rect.height() * img_h).clamp(0.0, img_h);
                    (x, y)
                };

                if resp.drag_started() {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        let p = to_img(pos);
                        let color = PALETTE[self.color_idx].1;
                        let is_hl = self.tool == Tool::Highlighter;
                        let w = if is_hl {
                            self.stroke_size * 4.5
                        } else {
                            self.stroke_size
                        };

                        self.active_annotation = Some(match self.tool {
                            Tool::Pen | Tool::Highlighter => Annotation::Freehand {
                                points: vec![p],
                                color,
                                width: w,
                                is_highlighter: is_hl,
                            },
                            Tool::Rect => Annotation::Rect {
                                start: p,
                                end: p,
                                color,
                                width: w,
                            },
                            Tool::Arrow => Annotation::Arrow {
                                start: p,
                                end: p,
                                color,
                                width: w,
                            },
                        });
                    }
                }

                if resp.dragged() {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        let p = to_img(pos);
                        if let Some(ann) = &mut self.active_annotation {
                            match ann {
                                Annotation::Freehand { points, .. } => {
                                    if points
                                        .last()
                                        .map(|&(lx, ly)| (lx - p.0).hypot(ly - p.1) >= 1.5)
                                        .unwrap_or(true)
                                    {
                                        points.push(p);
                                    }
                                }
                                Annotation::Rect { end, .. } | Annotation::Arrow { end, .. } => {
                                    *end = p;
                                }
                            }
                        }
                    }
                }

                if resp.drag_stopped() {
                    if let Some(ann) = self.active_annotation.take() {
                        // A plain click with no drag produces a zero-size Rect/Arrow that paints
                        // nothing; pushing it would make Ctrl+Z appear to do nothing.
                        let degenerate = match ann {
                            Annotation::Rect { start, end, .. }
                            | Annotation::Arrow { start, end, .. } => {
                                (end.0 - start.0).hypot(end.1 - start.1) < 2.0
                            }
                            Annotation::Freehand { .. } => false,
                        };
                        if !degenerate {
                            self.annotations.push(ann);
                            self.rebuild_flattened(ctx);
                            self.copy_current_to_clipboard();
                        }
                    }
                }

                // Draw live preview on top of the texture while dragging
                self.draw_live_preview(ui.painter(), img_rect, img_w, img_h);
            });
    }
}
