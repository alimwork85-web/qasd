//! A squarified treemap (Bruls, Huizing, van Wijk, 2000): a rectangle split
//! into one rectangle per weight, their areas in proportion, each as close to
//! a square as a greedy fill gets.

/// The rectangles `[x, y, w, h]` of `weights` (largest first for the best
/// shapes) inside `[x, y, w, h]`. Weights that are not positive get no area.
pub fn squarify(weights: &[f64], area: [f64; 4]) -> Vec<[f64; 4]> {
    let [mut x, mut y, mut w, mut h] = area;
    let mut out = Vec::with_capacity(weights.len());
    let mut left: f64 = weights.iter().map(|v| v.max(0.0)).sum();
    let mut i = 0;
    while i < weights.len() {
        if left <= 0.0 || w <= 0.0 || h <= 0.0 {
            out.push([x, y, 0.0, 0.0]);
            i += 1;
            continue;
        }
        // Lay a row along the shorter side, for as long as it makes the row's worst shape better.
        let (side, scale) = (w.min(h), w * h / left);
        let worst = |sum: f64, big: f64, small: f64| {
            let s = sum * scale;
            (side * side * big * scale / (s * s)).max(s * s / (side * side * small * scale))
        };
        let (mut sum, mut big, mut small, mut end) = (0.0, 0.0f64, f64::MAX, i);
        while end < weights.len() {
            let v = weights[end].max(0.0);
            let (big2, small2) = (big.max(v), small.min(v.max(f64::MIN_POSITIVE)));
            if end > i && worst(sum + v, big2, small2) > worst(sum, big, small) {
                break;
            }
            (sum, big, small) = (sum + v, big2, small2);
            end += 1;
        }
        // (the last row takes what is left, whatever rounding did)
        let thick = if end == weights.len() { w.max(h) } else { sum * scale / side };
        let mut at = 0.0;
        for v in &weights[i..end] {
            let len = if sum > 0.0 { side * v.max(0.0) / sum } else { 0.0 };
            out.push(if w >= h { [x, y + at, thick, len] } else { [x + at, y, len, thick] });
            at += len;
        }
        if w >= h {
            (x, w) = (x + thick, w - thick);
        } else {
            (y, h) = (y + thick, h - thick);
        }
        left -= sum;
        i = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_match_weights_and_fill_the_box() {
        let v: Vec<f64> = (0..40).map(|i| 1000.0 / (i as f64 + 1.0).powf(1.3)).collect();
        let total: f64 = v.iter().sum();
        let r = squarify(&v, [10.0, 20.0, 460.0, 380.0]);
        assert_eq!(r.len(), v.len());
        for (a, w) in r.iter().zip(&v) {
            assert!((a[2] * a[3] - w / total * 460.0 * 380.0).abs() < 0.5, "{a:?} for {w}");
            assert!(a[0] >= 9.99 && a[1] >= 19.99 && a[0] + a[2] <= 470.01 && a[1] + a[3] <= 400.01, "{a:?} leaves the box");
        }
        for (i, a) in r.iter().enumerate() {
            for b in &r[i + 1..] {
                let over = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
                let down = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
                assert!(over < 0.01 || down < 0.01, "{a:?} and {b:?} overlap");
            }
        }
    }

    #[test]
    fn the_papers_example_and_the_edges() {
        // 6,6,4,3,2,2,1 in 6x4: the first row is the two sixes, side by side.
        let r = squarify(&[6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0], [0.0, 0.0, 6.0, 4.0]);
        assert_eq!((r[0], r[1]), ([0.0, 0.0, 3.0, 2.0], [0.0, 2.0, 3.0, 2.0]));
        assert!(squarify(&[], [0.0, 0.0, 6.0, 4.0]).is_empty());
        assert_eq!(squarify(&[5.0], [0.0, 0.0, 6.0, 4.0]), vec![[0.0, 0.0, 6.0, 4.0]]);
        for r in [squarify(&[0.0, 0.0], [0.0, 0.0, 6.0, 4.0]), squarify(&[3.0, 0.0], [0.0, 0.0, 6.0, 4.0]), squarify(&[1.0, 1.0], [0.0; 4])] {
            assert!(r.len() == 2 && r.iter().flatten().all(|v| v.is_finite()), "{r:?}");
        }
    }
}
