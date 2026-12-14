//! Time-series area/line charts painted directly with GPUI paths.
//!
//! The x axis is time: a chart shows `[now - window, now]`, where `now` is
//! supplied by the caller. Moving `now` a little each frame between samples is
//! what makes the charts glide instead of jump (see `MonitorState::display_now`).

use gpui_kit::*;

use crate::history::{Point as Sample, Series};

/// One line on a chart.
pub struct Line {
    pub points: Vec<Sample>,
    pub color: Hsla,
    /// Fill the area under the line with a fading gradient.
    pub fill: bool,
}

impl Line {
    pub fn new(series: &Series, color: Hsla) -> Self {
        Self {
            points: series.to_vec(),
            color,
            fill: true,
        }
    }

    pub fn stroke_only(mut self) -> Self {
        self.fill = false;
        self
    }
}

/// Everything needed to paint one chart.
pub struct ChartSpec {
    pub lines: Vec<Line>,
    /// Value at the top of the chart.
    pub max: f32,
    /// Right edge of the chart, in history seconds.
    pub now: f64,
    /// Width of the chart, in seconds.
    pub window: f64,
    pub grid: Hsla,
    /// Number of horizontal grid divisions (0 for none).
    pub grid_rows: usize,
    pub stroke_width: Pixels,
}

impl ChartSpec {
    pub fn new(now: f64, window: f64, max: f32, grid: Hsla) -> Self {
        Self {
            lines: Vec::new(),
            max,
            now,
            window,
            grid,
            grid_rows: 4,
            stroke_width: px(1.5),
        }
    }

    pub fn line(mut self, line: Line) -> Self {
        self.lines.push(line);
        self
    }

    pub fn grid_rows(mut self, rows: usize) -> Self {
        self.grid_rows = rows;
        self
    }

    pub fn stroke_width(mut self, width: Pixels) -> Self {
        self.stroke_width = width;
        self
    }

    /// A canvas element that fills its parent.
    pub fn into_element(self) -> impl IntoElement {
        canvas(|_, _, _| {}, move |bounds, _, window, _| self.paint(bounds, window))
            .size_full()
    }

    fn paint(self, bounds: Bounds<Pixels>, window: &mut Window) {
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        if width <= 1.0 || height <= 1.0 {
            return;
        }

        for i in 1..self.grid_rows {
            let y = bounds.top() + bounds.size.height * (i as f32 / self.grid_rows as f32);
            window.paint_quad(fill(
                Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(1.))),
                self.grid,
            ));
        }

        let max = if self.max.is_finite() && self.max > 0.0 {
            self.max
        } else {
            1.0
        };
        let window_secs = self.window.max(0.001);
        let left_t = self.now - window_secs;
        let to_xy = |(t, v): Sample| {
            let x = width * ((t - left_t) / window_secs) as f32;
            let y = height * (1.0 - (v / max).clamp(0.0, 1.0));
            point(bounds.left() + px(x), bounds.top() + px(y))
        };

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for line in &self.lines {
                let visible = visible_points(&line.points, left_t, self.now);
                if visible.len() < 2 {
                    continue;
                }
                let screen: Vec<Point<Pixels>> = decimate(visible, width as usize * 2)
                    .map(to_xy)
                    .collect();

                if line.fill {
                    let mut area = PathBuilder::fill();
                    let first = screen[0];
                    let last = screen[screen.len() - 1];
                    area.move_to(point(first.x, bounds.bottom()));
                    for p in &screen {
                        area.line_to(*p);
                    }
                    area.line_to(point(last.x, bounds.bottom()));
                    area.close();
                    if let Ok(path) = area.build() {
                        window.paint_path(
                            path,
                            linear_gradient(
                                180.,
                                linear_color_stop(line.color.opacity(0.32), 0.),
                                linear_color_stop(line.color.opacity(0.02), 1.),
                            ),
                        );
                    }
                }

                let mut stroke = PathBuilder::stroke(self.stroke_width);
                stroke.move_to(screen[0]);
                for p in &screen[1..] {
                    stroke.line_to(*p);
                }
                if let Ok(path) = stroke.build() {
                    window.paint_path(path, line.color);
                }
            }
        });
    }
}

/// The slice of points needed to draw `[left, right]`, including one point on
/// each side so the line reaches the edges.
fn visible_points(points: &[Sample], left: f64, right: f64) -> &[Sample] {
    if points.is_empty() {
        return points;
    }
    let start = points.partition_point(|&(t, _)| t < left).saturating_sub(1);
    let end = (points.partition_point(|&(t, _)| t <= right) + 1).min(points.len());
    if start >= end {
        return &points[0..0];
    }
    &points[start..end]
}

/// Thins a series to about `budget` points by keeping each bucket's peak,
/// so spikes survive when there are more samples than pixels.
fn decimate(points: &[Sample], budget: usize) -> impl Iterator<Item = Sample> + '_ {
    let budget = budget.max(2);
    let step = points.len().div_ceil(budget).max(1);
    points.chunks(step).map(move |chunk| {
        if step == 1 {
            chunk[0]
        } else {
            let peak = chunk
                .iter()
                .copied()
                .fold(chunk[0], |best, p| if p.1 > best.1 { p } else { best });
            (chunk[chunk.len() / 2].0, peak.1)
        }
    })
}

/// Rounds a maximum up to a "nice" axis value: 1, 2, 2.5 or 5 times a power of ten
/// (or of 1024 for byte rates, which keeps axis labels like "4 MiB/s" round).
pub fn nice_max(value: f32, bytes: bool) -> f32 {
    if !value.is_finite() || value <= 0.0 {
        return if bytes { 1024.0 } else { 1.0 };
    }
    let (base, steps): (f32, &[f32]) = if bytes {
        (1024.0, &[1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0, 256.0, 512.0])
    } else {
        (10.0, &[1.0, 2.0, 2.5, 5.0])
    };
    let mut magnitude = 1.0f32;
    while magnitude * base <= value {
        magnitude *= base;
    }
    while magnitude > value && magnitude > 1.0 {
        magnitude /= base;
    }
    for &s in steps {
        if magnitude * s >= value {
            return magnitude * s;
        }
    }
    magnitude * base
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the gpui glob would shadow the built-in `#[test]`.
    use super::{Sample, decimate, nice_max, visible_points};

    #[test]
    fn visible_points_include_edge_neighbours() {
        let pts: Vec<Sample> = (0..10).map(|i| (i as f64, i as f32)).collect();
        let v = visible_points(&pts, 3.5, 6.5);
        assert_eq!(v.first().unwrap().0, 3.0);
        assert_eq!(v.last().unwrap().0, 7.0);
        assert!(visible_points(&[], 0.0, 1.0).is_empty());
        assert_eq!(visible_points(&pts, 100.0, 200.0).len(), 1);
    }

    #[test]
    fn decimation_keeps_peaks() {
        let mut pts: Vec<Sample> = (0..1000).map(|i| (i as f64, 1.0)).collect();
        pts[537].1 = 99.0;
        let thin: Vec<Sample> = decimate(&pts, 100).collect();
        assert!(thin.len() <= 100);
        assert!(thin.iter().any(|p| p.1 == 99.0));
        let same: Vec<Sample> = decimate(&pts[..10], 100).collect();
        assert_eq!(same.len(), 10);
    }

    #[test]
    fn nice_max_rounds_up() {
        assert_eq!(nice_max(0.0, false), 1.0);
        assert_eq!(nice_max(3.2, false), 5.0);
        assert_eq!(nice_max(42.0, false), 50.0);
        assert_eq!(nice_max(100.0, false), 100.0);
        assert_eq!(nice_max(1500.0, true), 2048.0);
        assert_eq!(nice_max(3.0 * 1024.0 * 1024.0, true), 4.0 * 1024.0 * 1024.0);
        assert_eq!(nice_max(700.0, true), 1024.0);
    }
}
