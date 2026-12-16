//! Draws the tray icon: a rounded square in the usage colour (green / orange
//! / red, grey when unknown or stale) with the percentage in white - the
//! Windows equivalent of the extension's toolbar badge. Drawn by hand from a
//! tiny built-in digit font so no font files or image libraries are needed.

const SIZE: usize = 32;

// 3x5 pixel digits, one row per entry, bits left to right.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111], // 0
    [0b010, 0b110, 0b010, 0b010, 0b111], // 1
    [0b111, 0b001, 0b111, 0b100, 0b111], // 2
    [0b111, 0b001, 0b111, 0b001, 0b111], // 3
    [0b101, 0b101, 0b111, 0b001, 0b001], // 4
    [0b111, 0b100, 0b111, 0b001, 0b111], // 5
    [0b111, 0b100, 0b111, 0b101, 0b111], // 6
    [0b111, 0b001, 0b010, 0b010, 0b010], // 7
    [0b111, 0b101, 0b111, 0b101, 0b111], // 8
    [0b111, 0b101, 0b111, 0b001, 0b111], // 9
];
// Shown when there's no number (not logged in / no data yet).
const DASH: [u8; 5] = [0b000, 0b000, 0b111, 0b000, 0b000];

pub const GREEN: (u8, u8, u8) = (0x12, 0xb7, 0x6a);
pub const ORANGE: (u8, u8, u8) = (0xf7, 0x90, 0x09);
pub const RED: (u8, u8, u8) = (0xd9, 0x2d, 0x20);
pub const GREY: (u8, u8, u8) = (0x70, 0x6e, 0x6b);

pub fn color_for(pct: f64) -> (u8, u8, u8) {
    if pct >= 90.0 {
        RED
    } else if pct >= 60.0 {
        ORANGE
    } else {
        GREEN
    }
}

/// RGBA pixels (32x32) for `pct` (None draws a dash).
pub fn render(pct: Option<u32>, color: (u8, u8, u8)) -> Vec<u8> {
    let mut px = vec![0u8; SIZE * SIZE * 4];
    // Rounded square background (corner radius 6).
    let r = 6.0f64;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
            let cx = fx.clamp(r, SIZE as f64 - r);
            let cy = fy.clamp(r, SIZE as f64 - r);
            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let alpha = (r + 0.5 - d).clamp(0.0, 1.0);
            if alpha > 0.0 {
                let i = (y * SIZE + x) * 4;
                px[i] = color.0;
                px[i + 1] = color.1;
                px[i + 2] = color.2;
                px[i + 3] = (alpha * 255.0) as u8;
            }
        }
    }

    let glyphs: Vec<&[u8; 5]> = match pct {
        Some(p) => p.min(100).to_string().bytes().map(|b| &DIGITS[(b - b'0') as usize]).collect(),
        None => vec![&DASH],
    };
    // Biggest scale that fits: 2 digits at 4x (12x20 each), 3 digits ("100") at 3x.
    let scale = if glyphs.len() >= 3 { 3 } else { 4 };
    let gap = if glyphs.len() >= 3 { 1 } else { 2 };
    let glyph_w = 3 * scale;
    let total_w = glyphs.len() * glyph_w + (glyphs.len() - 1) * gap;
    let left = (SIZE - total_w) / 2;
    let top = (SIZE - 5 * scale) / 2;
    for (g, glyph) in glyphs.iter().enumerate() {
        let gx = left + g * (glyph_w + gap);
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..3 {
                if bits & (0b100 >> col) == 0 {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        let x = gx + col * scale + dx;
                        let y = top + row * scale + dy;
                        let i = (y * SIZE + x) * 4;
                        px[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
                    }
                }
            }
        }
    }
    px
}

pub fn image(pct: Option<u32>, color: (u8, u8, u8)) -> tauri::image::Image<'static> {
    tauri::image::Image::new_owned(render(pct, color), SIZE as u32, SIZE as u32)
}

/// macOS menu bar: just a coloured dot (the % is shown as text beside it).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn dot_image(color: (u8, u8, u8)) -> tauri::image::Image<'static> {
    let mut px = vec![0u8; SIZE * SIZE * 4];
    let (c, r) = (SIZE as f64 / 2.0, 7.0f64);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let d = ((x as f64 + 0.5 - c).powi(2) + (y as f64 + 0.5 - c).powi(2)).sqrt();
            let alpha = (r + 0.5 - d).clamp(0.0, 1.0);
            if alpha > 0.0 {
                let i = (y * SIZE + x) * 4;
                px[i..i + 4].copy_from_slice(&[color.0, color.1, color.2, (alpha * 255.0) as u8]);
            }
        }
    }
    tauri::image::Image::new_owned(px, SIZE as u32, SIZE as u32)
}
