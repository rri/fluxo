//! Charts drawn on the server as SVG (ST7), so they need no script and no inline style (the CSP
//! allows neither). Across, positions are percentages, so a chart fills any width without
//! stretching its text; down, they're pixels. app.js adds a crosshair and a tooltip; each chart's
//! numbers are also in a table for screen readers.
//!
//! The marks follow fluxo's data-viz rules: 2px lines with an 8px end dot ringed in the surface
//! colour; bars at most 24px wide, stacked with 2px gaps, the outer end rounded 4px and the base
//! square; hairline solid gridlines; one y-axis; text in text colours, never a series colour.
//! Series colours are roles (`c-…` classes), validated together in both themes.

use serde_json::json;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Line,
    /// Bars stacked up from the middle line, or down from it for series marked `below`.
    Stack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fmt {
    Count,
    Decimal,
}

pub struct Series {
    pub name: String,
    /// What it counts, beside its name in the legend ("new users this week").
    pub detail: String,
    /// Its colour role: `accent`, `orange`, `new`, `retained`, `resurrected`, `lapsed`, `churned`.
    pub color: &'static str,
    /// Drawn below the middle line (Stack).
    pub below: bool,
    pub values: Vec<Option<f64>>,
}

pub struct Chart {
    pub id: String,
    pub title: String,
    pub note: String,
    pub form: Form,
    pub fmt: Fmt,
    /// As wide as the page (two charts sit side by side otherwise).
    pub wide: bool,
    /// Short labels along the axis, and the long ones the tooltip and the table use.
    pub labels: Vec<String>,
    pub long_labels: Vec<String>,
    /// The last period is still running: its marks are drawn lighter, so a part-period isn't
    /// read as a fall.
    pub partial_last: bool,
    pub series: Vec<Series>,
}

const TOP: f64 = 24.0;
const H: f64 = 160.0;
const AXIS: f64 = 24.0;
const HEIGHT: f64 = TOP + H + AXIS;
/// The gap between stacked segments.
const GAP: f64 = 2.0;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A value as people read it: 1,284 / 12.9K / 1.2M; 3.4.
pub fn format(fmt: Fmt, v: f64) -> String {
    match fmt {
        Fmt::Count => {
            let a = v.abs();
            if a >= 1e6 {
                format!("{:.1}M", v / 1e6).replace(".0M", "M")
            } else if a >= 1e4 {
                format!("{:.1}K", v / 1e3).replace(".0K", "K")
            } else {
                let n = v.round() as i64;
                let s = n.abs().to_string();
                let mut out = String::new();
                for (i, c) in s.chars().enumerate() {
                    if i > 0 && (s.len() - i).is_multiple_of(3) {
                        out.push(',');
                    }
                    out.push(c);
                }
                if n < 0 { format!("−{out}") } else { out }
            }
        }
        Fmt::Decimal => {
            if v.fract() == 0.0 {
                format!("{v:.0}")
            } else {
                format!("{v:.1}")
            }
        }
    }
}

/// A clean top for the axis and the step between gridlines (1, 2, 2.5 or 5 times a power of ten;
/// whole numbers for counts).
pub fn scale(max: f64, fmt: Fmt) -> (f64, f64) {
    let max = if max.is_finite() && max > 0.0 { max } else { 1.0 };
    let raw = max / 4.0;
    let mag = 10f64.powf(raw.log10().floor());
    let mut step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw).unwrap_or(10.0 * mag);
    if fmt == Fmt::Count {
        step = step.max(1.0).ceil();
    }
    ((max / step).ceil() * step, step)
}

impl Chart {
    fn n(&self) -> usize {
        self.labels.len().max(1)
    }

    /// The largest total on one side of the middle line (a line chart has only the upper side).
    fn side(&self, below: bool) -> f64 {
        (0..self.n())
            .map(|i| {
                let v =
                    self.series.iter().filter(|s| s.below == below).filter_map(|s| s.values.get(i).copied().flatten());
                if self.form == Form::Line { v.fold(0.0, f64::max) } else { v.sum::<f64>() }
            })
            .fold(0.0f64, f64::max)
    }

    /// The axis: how far it reaches above the middle line and below it (0 for a line chart), and
    /// the step between gridlines. Both sides share the step, so a stack's sides are to scale
    /// with each other, and each reaches only as far as its own data.
    fn axis(&self) -> (f64, f64, f64) {
        // A side reaches below the line only when a series is drawn there.
        let below = self.form == Form::Stack && self.series.iter().any(|s| s.below);
        let (up, down) = (self.side(false), if below { self.side(true) } else { 0.0 });
        let (_, step) = scale(up.max(down), self.fmt);
        let reach = |v: f64| (v / step).ceil().max(1.0) * step;
        (reach(up), if below { reach(down) } else { 0.0 }, step)
    }

    fn center(&self, i: usize) -> f64 {
        (i as f64 + 0.5) * 100.0 / self.n() as f64
    }

    /// " partial" for the marks of a period still running.
    fn part(&self, i: usize) -> &'static str {
        if self.partial_last && i + 1 == self.n() { " partial" } else { "" }
    }

    /// Where `v` sits, in pixels from the top.
    fn y(&self, v: f64) -> f64 {
        let (up, down, _) = self.axis();
        TOP + (up - v) / (up + down) * H
    }

    /// The values marked on the axis: 0 to the top, and for a stack down to the bottom.
    fn ticks(&self) -> Vec<f64> {
        let (up, down, step) = self.axis();
        let mut out = Vec::new();
        let mut t = 0.0;
        while t <= up + step / 2.0 {
            out.push(t);
            t += step;
        }
        let mut t = step;
        while t <= down + step / 2.0 {
            out.push(-t);
            t += step;
        }
        out
    }

    /// The y-axis labels: a narrow SVG beside the plot, sharing its heights.
    pub fn axis_svg(&self) -> String {
        let mut out = format!(r#"<svg class="yaxis" width="48" height="{HEIGHT}" aria-hidden="true">"#);
        for t in self.ticks() {
            out += &format!(
                r#"<text x="44" y="{:.1}" text-anchor="end">{}</text>"#,
                self.y(t) + 4.0,
                esc(&format(self.fmt, t.abs()))
            );
        }
        out + "</svg>"
    }

    /// The plot: gridlines, marks, the end label, axis labels, and hover targets.
    pub fn plot_svg(&self) -> String {
        let n = self.n();
        let y = |v: f64| self.y(v);
        let mut s = format!(
            r#"<svg class="plot" width="100%" height="{HEIGHT}" role="img" aria-label="{}" tabindex="0">"#,
            esc(&self.summary())
        );
        for t in self.ticks().into_iter().filter(|t| *t != 0.0) {
            s += &format!(r#"<line class="grid" x1="0" x2="100%" y1="{0:.1}" y2="{0:.1}"/>"#, y(t));
        }
        s += &format!(r#"<line class="base" x1="0" x2="100%" y1="{0:.1}" y2="{0:.1}"/>"#, y(0.0));
        // The crosshair, moved by app.js.
        s += &format!(r#"<line class="cross" x1="0" x2="0" y1="{TOP}" y2="{}" visibility="hidden"/>"#, TOP + H);

        match self.form {
            Form::Stack => {
                // Bars come in two widths, for wide screens (lg) and phones (sm); CSS shows one.
                let w = (if self.wide { 520.0 } else { 260.0 } / n as f64).floor().clamp(3.0, 24.0);
                let w_sm = (170.0 / n as f64).floor().clamp(2.0, 12.0);
                for i in 0..n {
                    for below in [false, true] {
                        let segs: Vec<(&Series, f64)> = self
                            .series
                            .iter()
                            .filter(|s| s.below == below)
                            .filter_map(|s| s.values.get(i).copied().flatten().filter(|v| *v > 0.0).map(|v| (s, v)))
                            .collect();
                        // Read top to bottom, a stack is in the legend's order: those above the line
                        // stack up from it last-listed first.
                        let mut segs = segs;
                        if !below {
                            segs.reverse();
                        }
                        let sign = if below { -1.0 } else { 1.0 };
                        let mut from = 0.0;
                        for (k, (series, v)) in segs.iter().enumerate() {
                            let to = from + v;
                            // A gap between segments: each but the first starts 2px further out.
                            let gap = if k == 0 { 0.0 } else { GAP * sign };
                            let (start, end) = (y(sign * from) - gap, y(sign * to));
                            from = to;
                            if (end - start) * sign > -0.5 {
                                continue; // too small to show past the gap
                            }
                            let (cls, outer) = (format!("bar c-{}{}", series.color, self.part(i)), k + 1 == segs.len());
                            s += &format!(
                                r#"<svg x="{:.3}%" y="0" overflow="visible"><path class="{cls} lg" d="{}"/><path class="{cls} sm" d="{}"/></svg>"#,
                                self.center(i),
                                bar(-w / 2.0, w / 2.0, start, end, outer),
                                bar(-w_sm / 2.0, w_sm / 2.0, start, end, outer)
                            );
                        }
                    }
                }
            }
            Form::Line => {
                let mut ends: Vec<(usize, f64, bool)> = Vec::new();
                for series in &self.series {
                    let pts: Vec<(usize, f64)> =
                        series.values.iter().enumerate().filter_map(|(i, v)| v.map(|v| (i, v))).collect();
                    for w in series.values.windows(2).enumerate() {
                        if let (i, [Some(a), Some(b)]) = w {
                            s += &format!(
                                r#"<line class="line c-{}{}" x1="{:.3}%" y1="{:.1}" x2="{:.3}%" y2="{:.1}"/>"#,
                                series.color,
                                self.part(i + 1),
                                self.center(i),
                                y(*a),
                                self.center(i + 1),
                                y(*b)
                            );
                        }
                    }
                    if let Some(&(i, v)) = pts.last() {
                        // The label goes where the line doesn't: below the dot when the line comes
                        // down into it.
                        let from_above = pts.len() >= 2 && pts[pts.len() - 2].1 > v;
                        s += &format!(
                            r#"<circle class="dot c-{}{}" cx="{:.3}%" cy="{:.1}" r="4"/>"#,
                            series.color,
                            self.part(i),
                            self.center(i),
                            y(v)
                        );
                        ends.push((i, v, from_above));
                    }
                }
                // End labels, unless two would collide (then the legend and tooltip carry them).
                let apart = ends.windows(2).all(|p| (y(p[0].1) - y(p[1].1)).abs() >= 16.0);
                if apart {
                    for (i, v, below) in &ends {
                        s += &format!(
                            r#"<text class="end" x="{:.3}%" y="{:.1}" text-anchor="end" dx="5">{}</text>"#,
                            self.center(*i),
                            if *below { y(*v) + 20.0 } else { y(*v) - 10.0 },
                            esc(&format(self.fmt, *v))
                        );
                    }
                }
            }
        }

        // Axis labels: about six (ten on a wide chart), or four on phones; the first and last kept
        // inside the plot.
        for (size, count) in [("lg", if self.wide { 10 } else { 6 }), ("sm", 4)] {
            let every = n.div_ceil(count).max(1);
            for i in 0..n {
                let last = i + 1 == n;
                // A label needs a whole step's room before the last one, or the two collide.
                if !(last || (i % every == 0 && n - 1 - i >= every)) {
                    continue;
                }
                let (x, anchor) = match (i, last) {
                    (0, _) if n > 1 => (0.0, "start"),
                    (_, true) if n > 1 => (100.0, "end"),
                    _ => (self.center(i), "middle"),
                };
                s += &format!(
                    r#"<text class="xlabel {size}" x="{x:.3}%" y="{:.1}" text-anchor="{anchor}">{}</text>"#,
                    TOP + H + 17.0,
                    esc(&self.labels[i])
                );
            }
        }
        for i in 0..n {
            s += &format!(
                r#"<rect class="hit" x="{:.3}%" y="0" width="{:.3}%" height="{}" data-i="{i}"/>"#,
                i as f64 * 100.0 / n as f64,
                100.0 / n as f64,
                TOP + H
            );
        }
        s + "</svg>"
    }

    /// What the chart shows, for screen readers: each series' latest value.
    pub fn summary(&self) -> String {
        let latest: Vec<String> = self
            .series
            .iter()
            .filter_map(|s| {
                let (i, v) = s.values.iter().enumerate().rev().find_map(|(i, v)| v.map(|v| (i, v)))?;
                Some(format!(
                    "{} {} ({})",
                    s.name,
                    format(self.fmt, v),
                    self.long_labels.get(i).cloned().unwrap_or_default()
                ))
            })
            .collect();
        format!("{}: {}.", self.title, latest.join("; "))
    }

    /// For app.js's tooltip: the long labels and each series' values, formatted.
    pub fn points_json(&self) -> String {
        json!({
            "labels": self.long_labels,
            "series": self.series.iter().map(|s| json!({
                "name": s.name,
                "color": s.color,
                "values": s.values.iter().map(|v| v.map(|v| format(self.fmt, v))).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
        .to_string()
    }

    /// The numbers, newest first: one row a period, a column a series.
    pub fn rows(&self) -> Vec<(String, Vec<String>)> {
        self.long_labels
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let cells = self
                    .series
                    .iter()
                    .map(|s| s.values.get(i).copied().flatten().map_or("–".to_string(), |v| format(self.fmt, v)))
                    .collect();
                (l.clone(), cells)
            })
            .rev()
            .collect()
    }
}

/// A bar from `start` to `end` (above or below it); with `round`, 4px rounded at `end`. The start
/// is always square.
fn bar(x0: f64, x1: f64, start: f64, end: f64, round: bool) -> String {
    let r = if round { 4f64.min((x1 - x0) / 2.0).min((start - end).abs()) } else { 0.0 };
    let dir = if end < start { 1.0 } else { -1.0 };
    format!(
        "M{x0:.1} {start:.1}V{:.1}Q{x0:.1} {end:.1} {:.1} {end:.1}H{:.1}Q{x1:.1} {end:.1} {x1:.1} {:.1}V{start:.1}Z",
        end + dir * r,
        x0 + r,
        x1 - r,
        end + dir * r
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(form: Form, series: Vec<Series>) -> Chart {
        Chart {
            id: "x".into(),
            title: "Users <b>".into(),
            note: String::new(),
            form,
            fmt: Fmt::Count,
            wide: false,
            labels: vec!["1".into(), "2".into(), "3".into()],
            long_labels: vec!["Day 1".into(), "Day 2".into(), "Day 3".into()],
            partial_last: true,
            series,
        }
    }

    fn series(name: &str, below: bool, values: Vec<Option<f64>>) -> Series {
        Series { name: name.into(), detail: String::new(), color: "accent", below, values }
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(format(Fmt::Count, 1284.0), "1,284");
        assert_eq!(format(Fmt::Count, 12_940.0), "12.9K");
        assert_eq!(format(Fmt::Count, 2_000_000.0), "2M");
        assert_eq!(format(Fmt::Decimal, 4.0), "4");
        assert_eq!(format(Fmt::Decimal, 4.5), "4.5");
    }

    #[test]
    fn axes_get_clean_steps() {
        assert_eq!(scale(7.0, Fmt::Count), (8.0, 2.0));
        assert_eq!(scale(1.0, Fmt::Count), (1.0, 1.0));
        assert_eq!(scale(0.0, Fmt::Count), (1.0, 1.0));
        assert_eq!(scale(930.0, Fmt::Count), (1000.0, 250.0));
    }

    #[test]
    fn lines_have_hover_targets_gaps_and_escaped_text() {
        let c = chart(Form::Line, vec![series("Active", false, vec![Some(1.0), None, Some(3.0)])]);
        let svg = c.plot_svg();
        assert_eq!(svg.matches("class=\"hit\"").count(), 3);
        assert_eq!(svg.matches("class=\"line").count(), 0, "no line across a gap");
        assert!(svg.contains("Users &lt;b&gt;"));
        assert!(!svg.contains("style="), "no inline style (CSP)");
        assert!(svg.contains(r#"class="dot c-accent partial""#), "the running period's mark is set apart");
        assert_eq!(c.rows()[0], ("Day 3".to_string(), vec!["3".to_string()]), "newest first");
    }

    #[test]
    fn stacks_rise_and_fall_from_the_middle_and_scale_to_the_bigger_side() {
        let c = chart(
            Form::Stack,
            vec![
                series("New", false, vec![Some(2.0), Some(1.0), None]),
                series("Retained", false, vec![Some(3.0), Some(0.0), None]),
                series("Lapsed", true, vec![Some(6.0), None, None]),
            ],
        );
        assert_eq!((c.side(false), c.side(true)), (5.0, 6.0), "each side's largest total");
        assert_eq!(c.axis(), (6.0, 6.0, 2.0), "both sides on one step");
        let svg = c.plot_svg();
        assert_eq!(svg.matches(r#" lg" d="#).count(), 4, "zero and missing values draw nothing");
        assert_eq!(svg.matches(r#" sm" d="#).count(), 4, "and each bar has its phone width");
        // A small lower side reaches only as far as it needs, on the same scale.
        let lop =
            chart(Form::Stack, vec![series("Up", false, vec![Some(100.0)]), series("Down", true, vec![Some(10.0)])]);
        let (up, down, step) = lop.axis();
        assert_eq!((up, down, step), (100.0, 25.0, 25.0));
        assert!((lop.y(0.0) - (TOP + H * 0.8)).abs() < 1e-9, "the middle line sits 4/5 of the way down");
        let only_up = chart(Form::Stack, vec![series("Up", false, vec![Some(10.0)])]);
        assert_eq!(only_up.axis().1, 0.0, "nothing below the line: no room kept for it");
    }
}
