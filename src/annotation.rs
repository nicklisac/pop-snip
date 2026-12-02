use anyhow::{anyhow, Result};
use image::{ColorType, ImageEncoder};
use tiny_skia::{Color, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Pen,
    Highlighter,
    Rect,
    Arrow,
}

/// All coordinates are stored in **image pixel space** `(0..width, 0..height)`,
/// so resizing/zooming the editor window never distorts markup.
#[derive(Debug, Clone)]
pub enum Annotation {
    Freehand {
        points: Vec<(f32, f32)>,
        color: [u8; 4],
        width: f32,
        is_highlighter: bool,
    },
    Rect {
        start: (f32, f32),
        end: (f32, f32),
        color: [u8; 4],
        width: f32,
    },
    Arrow {
        start: (f32, f32),
        end: (f32, f32),
        color: [u8; 4],
        width: f32,
    },
}

/// Flatten the base RGBA8 image + all annotations into a fresh RGBA8 buffer at native resolution.
pub fn flatten_to_rgba(
    width: u32,
    height: u32,
    base_rgba: &[u8],
    annotations: &[Annotation],
) -> Result<Vec<u8>> {
    if annotations.is_empty() {
        return Ok(base_rgba.to_vec());
    }

    let mut pixmap = Pixmap::new(width, height)
        .ok_or_else(|| anyhow!("invalid image dimensions {width}x{height}"))?;

    // Copy base opaque RGBA8 into tiny-skia's premultiplied RGBA8 buffer.
    // Since base_rgba has alpha = 255, straight RGBA == premultiplied RGBA.
    pixmap.data_mut().copy_from_slice(base_rgba);

    for ann in annotations {
        match ann {
            Annotation::Freehand {
                points,
                color,
                width: stroke_w,
                is_highlighter,
            } => {
                if points.is_empty() {
                    continue;
                }
                let mut pb = PathBuilder::new();
                pb.move_to(points[0].0, points[0].1);
                if points.len() == 1 {
                    pb.line_to(points[0].0 + 0.1, points[0].1 + 0.1);
                } else {
                    for &(x, y) in &points[1..] {
                        pb.line_to(x, y);
                    }
                }
                if let Some(path) = pb.finish() {
                    let mut paint = Paint::default();
                    let alpha = if *is_highlighter { 100 } else { color[3] };
                    paint.set_color(Color::from_rgba8(color[0], color[1], color[2], alpha));
                    paint.anti_alias = true;
                    let stroke = Stroke {
                        width: *stroke_w,
                        line_cap: if *is_highlighter {
                            LineCap::Square
                        } else {
                            LineCap::Round
                        },
                        line_join: LineJoin::Round,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
            Annotation::Rect {
                start,
                end,
                color,
                width: stroke_w,
            } => {
                let x = start.0.min(end.0);
                let y = start.1.min(end.1);
                let w = (start.0 - end.0).abs();
                let h = (start.1 - end.1).abs();
                if w < 1.0 || h < 1.0 {
                    continue;
                }
                let mut pb = PathBuilder::new();
                pb.move_to(x, y);
                pb.line_to(x + w, y);
                pb.line_to(x + w, y + h);
                pb.line_to(x, y + h);
                pb.close();
                if let Some(path) = pb.finish() {
                    let mut paint = Paint::default();
                    paint.set_color(Color::from_rgba8(color[0], color[1], color[2], color[3]));
                    paint.anti_alias = true;
                    let stroke = Stroke {
                        width: *stroke_w,
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Miter,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
            Annotation::Arrow {
                start,
                end,
                color,
                width: stroke_w,
            } => {
                let dx = end.0 - start.0;
                let dy = end.1 - start.1;
                let len = (dx * dx + dy * dy).sqrt();
                if len < 2.0 {
                    continue;
                }
                let head_len = (stroke_w * 4.5).clamp(12.0, len * 0.45);
                let angle = dy.atan2(dx);
                let spread = 0.48_f32; // ~27.5 degrees

                let left = (
                    end.0 - head_len * (angle - spread).cos(),
                    end.1 - head_len * (angle - spread).sin(),
                );
                let right = (
                    end.0 - head_len * (angle + spread).cos(),
                    end.1 - head_len * (angle + spread).sin(),
                );

                let mut pb = PathBuilder::new();
                pb.move_to(start.0, start.1);
                pb.line_to(end.0, end.1);
                pb.move_to(left.0, left.1);
                pb.line_to(end.0, end.1);
                pb.line_to(right.0, right.1);

                if let Some(path) = pb.finish() {
                    let mut paint = Paint::default();
                    paint.set_color(Color::from_rgba8(color[0], color[1], color[2], color[3]));
                    paint.anti_alias = true;
                    let stroke = Stroke {
                        width: *stroke_w,
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
        }
    }

    // Output is opaque (base alpha was 255), so premultiplied == straight RGBA8.
    let mut out = pixmap.take();
    for px in out.chunks_exact_mut(4) {
        px[3] = 255;
    }
    Ok(out)
}

/// Encode straight RGBA8 pixels into PNG bytes.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut buf);
    encoder.write_image(rgba, width, height, ColorType::Rgba8.into())?;
    Ok(buf)
}
