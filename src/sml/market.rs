//! Price statistics of a set of listings: plain numbers, nothing about demand or sales.
use serde::Serialize;

/// Basic descriptive statistics of a slice of positive finite values.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stats {
    pub count: usize,
    pub mean: f64,
    pub median: f64,
    pub min: f64,
    pub max: f64,
    pub q1: f64,
    pub q3: f64,
}

/// Compute descriptive statistics over finite, strictly positive values, or `None` if none remain.
pub fn stats(v: &[f64]) -> Option<Stats> {
    let mut vals: Vec<f64> = v.iter().copied().filter(|x| x.is_finite() && *x > 0.0).collect();
    if vals.is_empty() {
        return None;
    }
    vals.sort_by(f64::total_cmp);
    let count = vals.len();
    let sum: f64 = vals.iter().sum();
    Some(Stats {
        mean: sum / count as f64,
        median: quantile(&vals, 0.5),
        min: vals[0],
        max: vals[count - 1],
        q1: quantile(&vals, 0.25),
        q3: quantile(&vals, 0.75),
        count,
    })
}

/// Indices (into the input slice) of valid values outside the 1.5*IQR fences; empty if fewer than 5 valid values.
pub fn outliers(v: &[f64]) -> Vec<usize> {
    let idx: Vec<usize> = v.iter().enumerate().filter(|&(_, x)| x.is_finite() && *x > 0.0).map(|(i, _)| i).collect();
    if idx.len() < 5 {
        return Vec::new();
    }
    let vals: Vec<f64> = idx.iter().map(|&i| v[i]).collect();
    let Some(s) = stats(&vals) else { return Vec::new() };
    let iqr = s.q3 - s.q1;
    let lo = s.q1 - 1.5 * iqr;
    let hi = s.q3 + 1.5 * iqr;
    idx.into_iter().filter(|&i| v[i] < lo || v[i] > hi).collect()
}

fn quantile(sorted: &[f64], p: f64) -> f64 {
    let n = sorted.len();
    let pos = p * (n - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = (lo + 1).min(n - 1);
    let frac = pos - lo as f64;
    sorted[lo] * (1.0 - frac) + sorted[hi] * frac
}

/// A histogram bin spanning the half-open interval `[from, to)`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Bin {
    pub from: f64,
    pub to: f64,
    pub count: usize,
}

/// Bin `v` into at most `max_bins` equal-width bins, ignoring non-finite and non-positive values.
pub fn histogram(v: &[f64], max_bins: usize) -> Vec<Bin> {
    let valid: Vec<f64> = v.iter().copied().filter(|x| x.is_finite() && *x > 0.0).collect();
    if valid.is_empty() || max_bins == 0 {
        return Vec::new();
    }
    let min = valid.iter().fold(f64::INFINITY, |a, &x| a.min(x));
    let max = valid.iter().fold(f64::NEG_INFINITY, |a, &x| a.max(x));

    let mut width = max; // fallback: single bin covering everything
    'outer: for k in -2..=15 {
        for m in [1.0_f64, 2.0, 5.0] {
            let w = m * 10.0_f64.powi(k);
            if !w.is_finite() {
                continue;
            }
            let start = (min / w).floor() * w;
            let n = ((max - start) / w).floor() as usize + 1;
            if n <= max_bins {
                width = w;
                break 'outer;
            }
        }
    }

    let start = (min / width).floor() * width;
    let n_bins = (((max - start) / width).floor() as usize).saturating_add(1).min(max_bins);
    let mut counts = vec![0usize; n_bins];
    for &x in &valid {
        let mut idx = ((x - start) / width).floor() as usize;
        if idx >= n_bins {
            idx = n_bins - 1;
        }
        counts[idx] += 1;
    }
    (0..n_bins)
        .map(|i| Bin {
            from: start + (i as f64) * width,
            to: start + (i as f64 + 1.0) * width,
            count: counts[i],
        })
        .collect()
}

/// The bin with the largest count; ties are broken in favor of the earliest bin.
pub fn common_range(b: &[Bin]) -> Option<Bin> {
    let mut best: Option<&Bin> = None;
    for x in b {
        if best.is_none_or(|m| x.count > m.count) {
            best = Some(x);
        }
    }
    best.cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_empty_returns_none() {
        assert_eq!(stats(&[]), None);
    }

    #[test]
    fn stats_ignores_invalid() {
        let s = stats(&[1.0, f64::NAN, -2.0, 3.0, 0.0, f64::INFINITY]).unwrap();
        assert_eq!(s.count, 2);
        assert_eq!(s.mean, 2.0);
    }

    #[test]
    fn stats_all_invalid_returns_none() {
        assert_eq!(stats(&[0.0, -1.0, f64::NAN]), None);
    }

    #[test]
    fn stats_min_max_median() {
        let s = stats(&[5.0, 1.0, 3.0, 2.0, 4.0]).unwrap();
        assert_eq!((s.min, s.max, s.median), (1.0, 5.0, 3.0));
    }

    #[test]
    fn stats_quartiles_interpolated() {
        let s = stats(&[1.0, 2.0, 3.0, 4.0]).unwrap();
        assert_eq!(s.q1, 1.75);
        assert_eq!(s.q3, 3.25);
    }

    #[test]
    fn outliers_too_few_is_empty() {
        assert!(outliers(&[1.0, 100.0, 1.0, 1.0]).is_empty());
    }

    #[test]
    fn outliers_finds_extreme() {
        let v = [5.0, 5.1, 5.2, 5.0, 4.9, 500.0];
        assert_eq!(outliers(&v), vec![5]);
    }

    #[test]
    fn outliers_skips_invalid_indices() {
        let v = [5.0, -1.0, 5.1, 5.2, 5.0, 4.9, 5.0, 5.0, 5.0, 900.0];
        assert_eq!(outliers(&v), vec![9]);
    }
}

#[cfg(test)]
mod histogram_tests {
    use super::*;

    #[test]
    fn empty_inputs() {
        assert!(histogram(&[], 5).is_empty());
        assert!(histogram(&[1.0], 0).is_empty());
    }

    #[test]
    fn filters_invalid_values() {
        let v = [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1.0, 2.0];
        let bins = histogram(&v, 4);
        assert_eq!(bins.iter().map(|b| b.count).sum::<usize>(), 2);
    }

    #[test]
    fn picks_width_five() {
        let v: Vec<f64> = (1..=10).map(|x| x as f64).collect();
        let bins = histogram(&v, 5);
        assert_eq!(bins.len(), 3);
        assert_eq!(bins[0], Bin { from: 0.0, to: 5.0, count: 4 });
        assert_eq!(bins[1], Bin { from: 5.0, to: 10.0, count: 5 });
        assert_eq!(bins[2], Bin { from: 10.0, to: 15.0, count: 1 });
    }

    #[test]
    fn picks_unit_width() {
        let bins = histogram(&[0.5, 1.5], 2);
        assert_eq!(bins, vec![Bin { from: 0.0, to: 1.0, count: 1 }, Bin { from: 1.0, to: 2.0, count: 1 },]);
    }

    #[test]
    fn common_range_ties_go_first() {
        assert_eq!(common_range(&[]), None);
        let bins = vec![Bin { from: 0.0, to: 1.0, count: 2 }, Bin { from: 1.0, to: 2.0, count: 5 }, Bin { from: 2.0, to: 3.0, count: 2 }];
        assert_eq!(common_range(&bins), bins.get(1).cloned());
        let tie = vec![Bin { from: 0.0, to: 1.0, count: 3 }, Bin { from: 1.0, to: 2.0, count: 3 }];
        assert_eq!(common_range(&tie), tie.first().cloned());
    }
}
