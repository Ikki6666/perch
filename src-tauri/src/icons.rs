//! Tray assets are rendered locally. The macOS versions are alpha-only so
//! AppKit can tint them for light/dark menu bars and accessibility modes.

#[cfg(target_os = "macos")]
const INK: [u8; 3] = [0, 0, 0];
#[cfg(not(target_os = "macos"))]
const INK: [u8; 3] = [36, 92, 73];

/// The rasterizer draws these styles in an 18-unit design space.
const GENERATED_SIZE: u32 = 42;
const GLYPH_SIZE: u32 = 16;
const DIGIT_SCALE: u32 = 4;
const DIGIT_WIDTH: u32 = 12;
const DIGIT_ADVANCE: u32 = 14;
const GLYPH_GAP: u32 = 4;
const TEXT_HEIGHT: u32 = 20;
const ROW_GAP: u32 = 4;
const TRAY_HEIGHT: u32 = 46;

fn ellipse(x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32) -> bool {
    let dx = (x - cx) / rx;
    let dy = (y - cy) / ry;
    dx * dx + dy * dy <= 1.0
}

fn polygon(x: f32, y: f32, points: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut previous = points[points.len() - 1];
    for &current in points {
        let crosses = (current.1 > y) != (previous.1 > y)
            && x
                < (previous.0 - current.0) * (y - current.1) / (previous.1 - current.1)
                    + current.0;
        if crosses {
            inside = !inside;
        }
        previous = current;
    }
    inside
}

fn shape(style: &str, x: f32, y: f32) -> bool {
    match style {
        "bird" => {
            ellipse(x, y, 10.4, 10.3, 4.3, 3.0)
                || ellipse(x, y, 13.2, 7.8, 2.1, 2.1)
                || polygon(x, y, &[(15.0, 7.2), (17.2, 8.2), (15.2, 9.0)])
                || polygon(
                    x,
                    y,
                    &[(10.6, 9.3), (8.2, 3.9), (6.6, 8.1), (2.3, 6.4), (7.3, 11.0)],
                )
                || polygon(
                    x,
                    y,
                    &[(7.2, 10.7), (2.2, 13.5), (4.5, 10.2), (6.9, 11.2)],
                )
        }
        "cat" => {
            ellipse(x, y, 9.0, 10.2, 5.2, 4.8)
                || polygon(x, y, &[(4.0, 8.2), (4.2, 3.4), (8.5, 6.3)])
                || polygon(x, y, &[(9.5, 6.3), (13.8, 3.4), (14.0, 8.2)])
        }
        "spark" => polygon(
            x,
            y,
            &[
                (9.0, 2.0),
                (10.8, 7.2),
                (16.0, 9.0),
                (10.8, 10.8),
                (9.0, 16.0),
                (7.2, 10.8),
                (2.0, 9.0),
                (7.2, 7.2),
            ],
        ),
        "paw" => {
            ellipse(x, y, 9.0, 11.7, 4.7, 3.7)
                || ellipse(x, y, 4.2, 8.4, 1.6, 1.9)
                || ellipse(x, y, 7.1, 5.5, 1.65, 2.0)
                || ellipse(x, y, 10.9, 5.5, 1.65, 2.0)
                || ellipse(x, y, 13.8, 8.4, 1.6, 1.9)
        }
        _ => false,
    }
}

fn generated_pixels(style: &str) -> (Vec<u8>, u32, u32) {
    const SAMPLES: u32 = 4;
    let size = GENERATED_SIZE;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let mut covered = 0u32;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let px =
                        (x as f32 + (sx as f32 + 0.5) / SAMPLES as f32) * 18.0 / size as f32;
                    let py =
                        (y as f32 + (sy as f32 + 0.5) / SAMPLES as f32) * 18.0 / size as f32;
                    if shape(style, px, py) {
                        covered += 1;
                    }
                }
            }
            let index = ((y * size + x) * 4) as usize;
            rgba[index] = INK[0];
            rgba[index + 1] = INK[1];
            rgba[index + 2] = INK[2];
            rgba[index + 3] = ((covered * 255) / (SAMPLES * SAMPLES)) as u8;
        }
    }
    (rgba, size, size)
}

/// Bilinear alpha upscale for the hand-tuned bird template.
fn scaled_alpha(source: &[u8], source_width: u32, source_height: u32, width: u32, height: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let sx = ((x as f32 + 0.5) * source_width as f32 / width as f32 - 0.5)
                .clamp(0.0, (source_width - 1) as f32);
            let sy = ((y as f32 + 0.5) * source_height as f32 / height as f32 - 0.5)
                .clamp(0.0, (source_height - 1) as f32);
            let x0 = sx.floor() as u32;
            let y0 = sy.floor() as u32;
            let x1 = (x0 + 1).min(source_width - 1);
            let y1 = (y0 + 1).min(source_height - 1);
            let fx = sx - x0 as f32;
            let fy = sy - y0 as f32;
            let at = |px: u32, py: u32| source[((py * source_width + px) * 4 + 3) as usize] as f32;
            let alpha = (at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx) * (1.0 - fy)
                + (at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx) * fy;
            let index = ((y * width + x) * 4) as usize;
            rgba[index] = INK[0];
            rgba[index + 1] = INK[1];
            rgba[index + 2] = INK[2];
            rgba[index + 3] = alpha.round().clamp(0.0, 255.0) as u8;
        }
    }
    rgba
}

fn base_icon(style: &str) -> (Vec<u8>, u32, u32) {
    if style == "bird" || style == "agent-hub" {
        #[cfg(target_os = "macos")]
        {
            const RGBA: &[u8; 36 * 36 * 4] =
                include_bytes!("../icons/tray-icon-template.rgba");
            return (
                scaled_alpha(RGBA, 36, 36, GENERATED_SIZE, GENERATED_SIZE),
                GENERATED_SIZE,
                GENERATED_SIZE,
            );
        }
        #[cfg(not(target_os = "macos"))]
        {
            const RGBA: &[u8; 32 * 32 * 4] =
                include_bytes!("../icons/tray-icon-color.rgba");
            return (RGBA.to_vec(), 32, 32);
        }
    }
    generated_pixels(style)
}

/// The Perch bird keeps the hand-tuned packaging asset; the decorative presets
/// use the small vector rasterizer above so every style remains local and
/// alpha-only on macOS.
pub fn tray_icon(style: &str) -> tauri::image::Image<'static> {
    let (rgba, width, height) = base_icon(style);
    tauri::image::Image::new_owned(rgba, width, height)
}

fn line_pixel(x: f32, y: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> bool {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let length = dx * dx + dy * dy;
    let t = if length == 0.0 {
        0.0
    } else {
        (((x - x1) * dx + (y - y1) * dy) / length).clamp(0.0, 1.0)
    };
    (x - (x1 + dx * t)).hypot(y - (y1 + dy * t)) <= 1.15
}

fn draw_glyph(pixels: &mut [u8], width: u32, x: u32, y: u32, kind: char) {
    for row in 0..GLYPH_SIZE {
        for column in 0..GLYPH_SIZE {
            let px = (column as f32 + 0.5) * 12.0 / GLYPH_SIZE as f32;
            let py = (row as f32 + 0.5) * 12.0 / GLYPH_SIZE as f32;
            let ink = if kind == '↗' {
                line_pixel(px, py, 1.0, 10.0, 10.0, 1.0)
                    || line_pixel(px, py, 4.0, 1.0, 10.0, 1.0)
                    || line_pixel(px, py, 10.0, 1.0, 10.0, 7.0)
            } else {
                line_pixel(px, py, 1.0, 6.0, 4.0, 9.0)
                    || line_pixel(px, py, 4.0, 9.0, 10.0, 1.0)
            };
            if !ink {
                continue;
            }
            let index = (((y + row) * width + x + column) * 4) as usize;
            pixels[index] = INK[0];
            pixels[index + 1] = INK[1];
            pixels[index + 2] = INK[2];
            pixels[index + 3] = 255;
        }
    }
}

fn digit_pattern(digit: char) -> [&'static str; 5] {
    match digit {
        '0' => ["111", "101", "101", "101", "111"],
        '1' => ["010", "110", "010", "010", "111"],
        '2' => ["111", "001", "111", "100", "111"],
        '3' => ["111", "001", "111", "001", "111"],
        '4' => ["101", "101", "111", "001", "001"],
        '5' => ["111", "100", "111", "001", "111"],
        '6' => ["111", "100", "111", "101", "111"],
        '7' => ["111", "001", "010", "010", "010"],
        '8' => ["111", "101", "111", "101", "111"],
        '9' => ["111", "101", "111", "001", "111"],
        _ => ["000", "000", "000", "000", "000"],
    }
}

fn draw_number(pixels: &mut [u8], width: u32, x: u32, y: u32, value: usize) {
    let text = value.min(99).to_string();
    for (offset, digit) in text.chars().enumerate() {
        let pattern = digit_pattern(digit);
        for (row, line) in pattern.iter().enumerate() {
            for (column, bit) in line.chars().enumerate() {
                if bit != '1' {
                    continue;
                }
                for scale_y in 0..DIGIT_SCALE {
                    for scale_x in 0..DIGIT_SCALE {
                        let px =
                            x + offset as u32 * DIGIT_ADVANCE + column as u32 * DIGIT_SCALE + scale_x;
                        let py = y + row as u32 * DIGIT_SCALE + scale_y;
                        let index = ((py * width + px) * 4) as usize;
                        pixels[index] = INK[0];
                        pixels[index + 1] = INK[1];
                        pixels[index + 2] = INK[2];
                        pixels[index + 3] = 255;
                    }
                }
            }
        }
    }
}

fn number_width(value: usize) -> u32 {
    let digits = value.min(99).to_string().chars().count() as u32;
    GLYPH_SIZE
        + GLYPH_GAP
        + digits * DIGIT_WIDTH
        + digits.saturating_sub(1) * (DIGIT_ADVANCE - DIGIT_WIDTH)
}

/// Renders the selected icon and up to two compact rows of counts into one
/// template image. AppKit can then lay out a true two-line status item without
/// clipping a newline-based text title.
pub fn tray_icon_with_counts(
    style: &str,
    running: usize,
    done: usize,
    show_running: bool,
    show_done: bool,
) -> tauri::image::Image<'static> {
    if !show_running && !show_done {
        return tray_icon(style);
    }
    let (base, base_width, base_height) = base_icon(style);
    let running = running.min(99);
    let done = done.min(99);
    let count_width = match (show_running, show_done) {
        (true, true) => number_width(running).max(number_width(done)),
        (true, false) => number_width(running),
        (false, true) => number_width(done),
        (false, false) => 0,
    };
    let width = base_width + if count_width == 0 { 0 } else { 4 + count_width };
    let height = base_height.max(TRAY_HEIGHT);
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let base_y = (height - base_height) / 2;
    for y in 0..base_height {
        let start = ((y * base_width) * 4) as usize;
        let end = start + (base_width * 4) as usize;
        let target = (((base_y + y) * width) * 4) as usize;
        pixels[target..target + end - start].copy_from_slice(&base[start..end]);
    }
    let text_x = base_width + 4;
    let draw = |pixels: &mut Vec<u8>, glyph: char, value: usize, row_y: u32| {
        draw_glyph(
            pixels,
            width,
            text_x,
            row_y + (TEXT_HEIGHT - GLYPH_SIZE) / 2,
            glyph,
        );
        draw_number(pixels, width, text_x + GLYPH_SIZE + GLYPH_GAP, row_y, value);
    };
    match (show_running, show_done) {
        (true, true) => {
            draw(&mut pixels, '↗', running, 1);
            draw(&mut pixels, '✓', done, 1 + TEXT_HEIGHT + ROW_GAP);
        }
        (true, false) => draw(&mut pixels, '↗', running, (height - TEXT_HEIGHT) / 2),
        (false, true) => draw(&mut pixels, '✓', done, (height - TEXT_HEIGHT) / 2),
        (false, false) => {}
    }
    tauri::image::Image::new_owned(pixels, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_generated_style_is_transparent_antialiased_and_distinct() {
        let mut images = Vec::new();
        for style in ["bird", "cat", "spark", "paw"] {
            let image = tray_icon(style);
            let pixels = image.rgba().to_vec();
            assert_eq!(pixels.len(), (GENERATED_SIZE * GENERATED_SIZE * 4) as usize);
            let alpha: Vec<_> = pixels.chunks_exact(4).map(|pixel| pixel[3]).collect();
            assert!(alpha.contains(&0));
            assert!(alpha.iter().any(|&value| value >= 240));
            assert!(alpha.iter().any(|&value| value > 0 && value < 240));
            assert_eq!(alpha[0], 0);
            assert!(images.iter().all(|other: &Vec<u8>| other != &pixels));
            images.push(pixels);
        }
    }

    #[test]
    fn two_counts_render_as_two_compact_rows_instead_of_wider_text() {
        let base = tray_icon("bird");
        let hidden =
            tray_icon_with_counts("bird", 2, 3, false, false);
        assert_eq!(hidden.rgba(), base.rgba());

        let single =
            tray_icon_with_counts("bird", 2, 3, true, false);
        let double =
            tray_icon_with_counts("bird", 2, 3, true, true);
        assert_eq!(single.width(), double.width());
        assert_eq!(double.height(), TRAY_HEIGHT);
        assert!(double.width() < base.width() * 3);

        let pixels = double.rgba();
        let alpha_at = |x: u32, y: u32| pixels[((y * double.width() + x) * 4 + 3) as usize];
        let text_x = base.width() + 4;
        let count_ink = |start: u32, end: u32| {
            (start..end).any(|y| (text_x..double.width()).any(|x| alpha_at(x, y) > 0))
        };
        assert!(count_ink(1, 22));
        assert!(count_ink(25, 46));
        assert!(!count_ink(22, 25));
        assert_ne!(single.rgba(), double.rgba());
    }
}
