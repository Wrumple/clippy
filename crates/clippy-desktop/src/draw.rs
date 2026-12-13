//! Set-of-marks: numbered boxes drawn over a window picture so a model can say "click 12".
//! A 3x5 bitmap font for digits, scaled; a box outline in a colour per mark and a filled tag
//! with the number in its top-left corner.

use crate::capture::Image;
use crate::util::Rect;

const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

/// Distinct, high-contrast outline colours (BGR).
const COLOURS: [[u8; 3]; 6] = [
    [0, 0, 230],
    [0, 160, 0],
    [220, 60, 0],
    [0, 140, 230],
    [200, 0, 200],
    [150, 120, 0],
];

fn outline(img: &mut Image, r: Rect, c: [u8; 3], t: i32) {
    img.fill(Rect::new(r.l, r.t, r.r, r.t + t), c);
    img.fill(Rect::new(r.l, r.b - t, r.r, r.b), c);
    img.fill(Rect::new(r.l, r.t, r.l + t, r.b), c);
    img.fill(Rect::new(r.r - t, r.t, r.r, r.b), c);
}

fn number(img: &mut Image, x: i32, y: i32, n: usize, scale: i32, c: [u8; 3]) -> i32 {
    let s = n.to_string();
    let mut cx = x;
    for ch in s.bytes() {
        let g = DIGITS[(ch - b'0') as usize];
        for (row, bits) in g.iter().enumerate() {
            for col in 0..3 {
                if bits & (0b100 >> col) != 0 {
                    img.fill(
                        Rect::xywh(cx + col * scale, y + row as i32 * scale, scale, scale),
                        c,
                    );
                }
            }
        }
        cx += 4 * scale;
    }
    cx - x
}

/// Draw each `(n, box)` (boxes in the image's own pixels). `scale` is the font's pixel size.
pub fn marks(img: &mut Image, marks: &[(usize, Rect)], scale: i32) {
    let scale = scale.max(1);
    let t = (scale / 2).max(1);
    for (i, (n, r)) in marks.iter().enumerate() {
        let c = COLOURS[i % COLOURS.len()];
        outline(img, *r, c, t);
        let tw = n.to_string().len() as i32 * 4 * scale + scale;
        let th = 7 * scale;
        // the tag sits on the box's top-left corner, inside the picture
        let tx = r.l.clamp(0, (img.w as i32 - tw).max(0));
        let ty = if r.t - th >= 0 {
            r.t - th
        } else {
            r.t.clamp(0, (img.h as i32 - th).max(0))
        };
        img.fill(Rect::xywh(tx, ty, tw, th), c);
        number(img, tx + scale, ty + scale, *n, scale, [255, 255, 255]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_draws_its_outline_and_tag() {
        let mut img = Image::new(100, 100);
        marks(&mut img, &[(7, Rect::new(20, 30, 80, 90))], 2);
        let at = |x: usize, y: usize| img.px[(y * 100 + x) * 4 + 2];
        assert_eq!(at(50, 30), 230); // top edge, red channel of the first colour
        assert_eq!(at(50, 60), 0); // inside stays clear
        assert!(
            img.px
                .chunks(4)
                .filter(|p| p[0] == 255 && p[1] == 255 && p[2] == 255)
                .count()
                > 0
        ); // the digit
    }
}
