//! Statistics shared by `render_timing` and `tooltip_timing`. Timing rows report the
//! median and nearest-rank percentiles of their samples in milliseconds and are never
//! asserted.

use std::time::Duration;

/// Every benchmark step reports a failed gate or setup error as a boxed error.
pub(crate) type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Sorts `samples` and returns their median and 95th percentile in milliseconds.
pub(crate) fn quantiles(samples: &mut [Duration]) -> Result<(f64, f64)> {
    samples.sort_unstable();
    let middle = samples.len() / 2;
    let median = (samples
        .get(middle - 1)
        .ok_or("no lower median")?
        .as_secs_f64()
        + samples.get(middle).ok_or("no upper median")?.as_secs_f64())
        * 500.0;
    let p95 = samples
        .get((samples.len() * 95).div_ceil(100) - 1)
        .ok_or("no p95")?
        .as_secs_f64()
        * 1000.0;
    Ok((median, p95))
}

/// Prints one timing row, `<key>,<median>,<p95>,<samples>`, with `decimals` places;
/// `key` is every leading column. Sorts `samples`.
pub(crate) fn print_row(
    key: std::fmt::Arguments<'_>,
    decimals: usize,
    samples: &mut [Duration],
) -> Result<()> {
    let (median, p95) = quantiles(samples)?;
    println!(
        "{key},{median:.decimals$},{p95:.decimals$},{}",
        samples.len()
    );
    Ok(())
}
