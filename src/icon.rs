// Procedurally drawn app icon: a rounded indigo tile with a 3×3 key grid.
// Shared between build.rs (exe .ico) and the app (tray icon) via include!.

/// Returns `size*size` RGBA pixels.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut px = vec![0u8; (size * size * 4) as usize];
    let tile_r = s * 0.22;
    let (top, bottom) = ([0x81, 0x8c, 0xf8], [0x4f, 0x46, 0xe5]);
    let pad = s * 0.2;
    let gap = s * 0.06;
    let cell = (s - 2.0 * pad - 2.0 * gap) / 3.0;
    let key_r = cell * 0.28;

    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let tile = coverage(rounded_rect_sd(fx, fy, 0.0, 0.0, s, s, tile_r));
            if tile <= 0.0 {
                continue;
            }
            let t = fy / s;
            let mut rgb = [0f32; 3];
            for c in 0..3 {
                rgb[c] = top[c] as f32 * (1.0 - t) + bottom[c] as f32 * t;
            }
            let mut key = 0f32;
            for row in 0..3 {
                for col in 0..3 {
                    let kx = pad + col as f32 * (cell + gap);
                    let ky = pad + row as f32 * (cell + gap);
                    key = key.max(coverage(rounded_rect_sd(fx, fy, kx, ky, cell, cell, key_r)));
                }
            }
            // The centre key is highlighted.
            let cx = pad + cell + gap;
            let center = coverage(rounded_rect_sd(fx, fy, cx, cx, cell, cell, key_r));
            let key_color = if center > 0.0 { [0x22, 0xd3, 0xee] } else { [0xff, 0xff, 0xff] };
            let key_alpha = if center > 0.0 { 1.0 } else { 0.92 };
            for c in 0..3 {
                rgb[c] = rgb[c] * (1.0 - key * key_alpha) + key_color[c] as f32 * key * key_alpha;
            }
            let i = ((y * size + x) * 4) as usize;
            px[i] = rgb[0] as u8;
            px[i + 1] = rgb[1] as u8;
            px[i + 2] = rgb[2] as u8;
            px[i + 3] = (tile * 255.0) as u8;
        }
    }
    px
}

fn rounded_rect_sd(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let qx = (px - cx).abs() - (w / 2.0 - r);
    let qy = (py - cy).abs() - (h / 2.0 - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

fn coverage(sd: f32) -> f32 {
    (0.5 - sd).clamp(0.0, 1.0)
}
