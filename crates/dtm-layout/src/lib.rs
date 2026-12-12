//! Squarified treemap layout (Bruls, Huizing & van Wijk, 2000).
//!
//! Pure geometry: give it a list of sizes and a rectangle, get back one rectangle per size
//! with area proportional to the size and aspect ratios kept close to 1.

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn area(&self) -> f64 {
        self.w.max(0.0) * self.h.max(0.0)
    }

    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }

    /// Shrink by `left/top/right/bottom` insets; never goes negative.
    pub fn inset(&self, left: f64, top: f64, right: f64, bottom: f64) -> Rect {
        Rect {
            x: self.x + left,
            y: self.y + top,
            w: (self.w - left - right).max(0.0),
            h: (self.h - top - bottom).max(0.0),
        }
    }
}

/// Lay out `sizes` inside `bounds`.
///
/// Returns one rectangle per input, **in input order**. Sizes may be in any order (they are
/// sorted internally, largest first). Zero, negative or non-finite sizes get an empty
/// rectangle at `bounds`' origin.
pub fn squarify(sizes: &[f64], bounds: Rect) -> Vec<Rect> {
    let empty = Rect::new(bounds.x, bounds.y, 0.0, 0.0);
    let mut out = vec![empty; sizes.len()];
    let valid = |v: f64| v.is_finite() && v > 0.0;
    let total: f64 = sizes.iter().copied().filter(|&v| valid(v)).sum();
    if total <= 0.0 || bounds.area() <= 0.0 {
        return out;
    }

    let mut order: Vec<usize> = (0..sizes.len()).filter(|&i| valid(sizes[i])).collect();
    order.sort_by(|&a, &b| sizes[b].total_cmp(&sizes[a]));
    let scale = bounds.area() / total;
    let areas: Vec<f64> = order.iter().map(|&i| sizes[i] * scale).collect();

    let mut rect = bounds;
    let mut start = 0;
    while start < areas.len() {
        let side = rect.w.min(rect.h);
        let mut end = start + 1;
        let mut best = worst_ratio(&areas[start..end], side);
        while end < areas.len() {
            let candidate = worst_ratio(&areas[start..=end], side);
            if candidate <= best {
                best = candidate;
                end += 1;
            } else {
                break;
            }
        }

        let row_sum: f64 = areas[start..end].iter().sum();
        let last = end == areas.len();
        if rect.w >= rect.h {
            // Column along the left edge.
            let col_w = if last || rect.h <= 0.0 {
                rect.w
            } else {
                (row_sum / rect.h).min(rect.w)
            };
            let mut y = rect.y;
            for k in start..end {
                let h = if row_sum > 0.0 {
                    rect.h * areas[k] / row_sum
                } else {
                    0.0
                };
                out[order[k]] = Rect::new(rect.x, y, col_w, h);
                y += h;
            }
            rect.x += col_w;
            rect.w -= col_w;
        } else {
            // Row along the top edge.
            let row_h = if last || rect.w <= 0.0 {
                rect.h
            } else {
                (row_sum / rect.w).min(rect.h)
            };
            let mut x = rect.x;
            for k in start..end {
                let w = if row_sum > 0.0 {
                    rect.w * areas[k] / row_sum
                } else {
                    0.0
                };
                out[order[k]] = Rect::new(x, rect.y, w, row_h);
                x += w;
            }
            rect.y += row_h;
            rect.h -= row_h;
        }
        start = end;
    }
    out
}

/// Worst aspect ratio in a row of `areas` laid along a side of length `side`.
fn worst_ratio(areas: &[f64], side: f64) -> f64 {
    let sum: f64 = areas.iter().sum();
    if sum <= 0.0 || side <= 0.0 {
        return f64::INFINITY;
    }
    let (mut max, mut min) = (f64::MIN, f64::MAX);
    for &a in areas {
        max = max.max(a);
        min = min.min(a);
    }
    let s2 = side * side;
    let sum2 = sum * sum;
    (s2 * max / sum2).max(sum2 / (s2 * min))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-6;

    fn check(sizes: &[f64], b: Rect) -> Vec<Rect> {
        let rects = squarify(sizes, b);
        assert_eq!(rects.len(), sizes.len());
        let total: f64 = sizes.iter().filter(|v| **v > 0.0).sum();
        for (s, r) in sizes.iter().zip(&rects) {
            if *s > 0.0 {
                let expected = s / total * b.area();
                assert!(
                    (r.area() - expected).abs() < 1e-6 * b.area().max(1.0),
                    "area {} vs {}",
                    r.area(),
                    expected
                );
                assert!(r.x >= b.x - EPS && r.y >= b.y - EPS);
                assert!(r.right() <= b.right() + EPS && r.bottom() <= b.bottom() + EPS);
            } else {
                assert_eq!(r.area(), 0.0);
            }
        }
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let (a, c) = (rects[i], rects[j]);
                let ox = (a.right().min(c.right()) - a.x.max(c.x)).max(0.0);
                let oy = (a.bottom().min(c.bottom()) - a.y.max(c.y)).max(0.0);
                assert!(ox * oy < 1e-6, "rects {i} and {j} overlap");
            }
        }
        rects
    }

    #[test]
    fn classic_example() {
        // Example from the paper: 6x4 rectangle.
        let sizes = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let rects = check(&sizes, Rect::new(0.0, 0.0, 6.0, 4.0));
        // The first two fill a 3-wide column on the left.
        assert!((rects[0].w - 3.0).abs() < EPS && (rects[1].w - 3.0).abs() < EPS);
    }

    #[test]
    fn unsorted_input_keeps_order() {
        let sizes = [1.0, 10.0, 5.0];
        let rects = check(&sizes, Rect::new(10.0, 20.0, 300.0, 100.0));
        assert!(rects[1].area() > rects[2].area() && rects[2].area() > rects[0].area());
    }

    #[test]
    fn zeros_and_empty() {
        check(&[0.0, 5.0, 0.0, 5.0], Rect::new(0.0, 0.0, 100.0, 100.0));
        assert!(squarify(&[], Rect::new(0.0, 0.0, 10.0, 10.0)).is_empty());
        let r = squarify(&[1.0, 2.0], Rect::new(0.0, 0.0, 0.0, 10.0));
        assert!(r.iter().all(|r| r.area() == 0.0));
        let r = squarify(&[0.0, f64::NAN], Rect::new(0.0, 0.0, 10.0, 10.0));
        assert!(r.iter().all(|r| r.area() == 0.0));
    }

    #[test]
    fn many_items_tall_and_wide() {
        let sizes: Vec<f64> = (1..=500).map(|i| (i * 37 % 101 + 1) as f64).collect();
        check(&sizes, Rect::new(0.0, 0.0, 1200.0, 300.0));
        check(&sizes, Rect::new(0.0, 0.0, 200.0, 900.0));
    }

    #[test]
    fn aspect_ratios_are_reasonable() {
        let sizes = vec![1.0; 100];
        let rects = squarify(&sizes, Rect::new(0.0, 0.0, 1000.0, 1000.0));
        for r in rects {
            let ratio = (r.w / r.h).max(r.h / r.w);
            assert!(ratio < 2.5, "ratio {ratio}");
        }
    }
}

pub mod nested;
pub use nested::{hit_test, layout, NestedOptions, Tile, TileKind};
