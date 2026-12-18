//! Kubelet eviction quantities and conservative byte arithmetic for a capacity snapshot.
use anyhow::{Context, Result, bail, ensure};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capacity {
    pub available: u64,
    pub capacity: u64,
    pub eviction: u64,
    pub minimum_reclaim: u64,
    pub peak: u64,
    pub required: u64,
}

impl Capacity {
    pub fn measure(
        available: u64,
        capacity: u64,
        hard: &str,
        reclaim: &str,
        peak: u64,
    ) -> Result<Self> {
        ensure!(
            capacity > 0 && available <= capacity,
            "invalid filesystem measurement"
        );
        let eviction = threshold_bytes(hard, capacity)?;
        let minimum_reclaim = threshold_bytes(reclaim, capacity)?;
        let required = eviction
            .checked_add(minimum_reclaim)
            .and_then(|bytes| bytes.checked_add(peak))
            .context("the required filesystem capacity exceeds its representable range")?;
        Ok(Self {
            available,
            capacity,
            eviction,
            minimum_reclaim,
            peak,
            required,
        })
    }

    pub fn sufficient(self) -> bool {
        self.available >= self.required
    }
}

/// A positive decimal quantity as an exact rational and its suffix. Keeping the
/// arithmetic integral avoids rounding down an eviction threshold or build estimate.
fn number(input: &str) -> Result<(u128, u128, &str)> {
    let input = input.strip_prefix('+').unwrap_or(input);
    let suffix_at = input
        .find(|character: char| !(character.is_ascii_digit() || character == '.'))
        .unwrap_or(input.len());
    let (digits, suffix) = input.split_at(suffix_at);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    ensure!(
        !whole.is_empty() || !fraction.is_empty(),
        "empty or negative eviction quantity"
    );
    ensure!(
        whole
            .bytes()
            .chain(fraction.bytes())
            .all(|byte| byte.is_ascii_digit()),
        "invalid eviction quantity"
    );
    let numerator: u128 = format!("{whole}{fraction}")
        .parse()
        .context("eviction quantity is outside its representable range")?;
    let denominator = 10_u128
        .checked_pow(u32::try_from(fraction.len())?)
        .context("eviction quantity precision is outside its representable range")?;
    Ok((numerator, denominator, suffix))
}

fn scale_decimal(numerator: u128, denominator: u128, exponent: i32) -> Result<(u128, u128)> {
    let factor = 10_u128
        .checked_pow(exponent.unsigned_abs())
        .context("eviction quantity exponent is outside its representable range")?;
    if exponent >= 0 {
        Ok((
            numerator
                .checked_mul(factor)
                .context("eviction quantity overflow")?,
            denominator,
        ))
    } else {
        Ok((
            numerator,
            denominator
                .checked_mul(factor)
                .context("eviction quantity precision overflow")?,
        ))
    }
}

fn decimal_exponent(suffix: &str) -> Result<i32> {
    Ok(match suffix {
        "n" => -9,
        "u" => -6,
        "m" => -3,
        "" => 0,
        "k" => 3,
        "M" => 6,
        "G" => 9,
        "T" => 12,
        "P" => 15,
        "E" => 18,
        suffix if suffix.starts_with(['e', 'E']) => suffix[1..]
            .parse()
            .context("invalid eviction quantity exponent")?,
        _ => bail!("unknown eviction quantity unit"),
    })
}

/// Kubernetes accepts percentage eviction thresholds and resource.Quantity values
/// (decimal SI, binary SI, and decimal exponent). Fractional bytes round up.
fn threshold_bytes(input: &str, capacity: u64) -> Result<u64> {
    let bytes = if let Some(percent) = input.strip_suffix('%') {
        let (numerator, denominator, suffix) = number(percent)?;
        ensure!(
            suffix.is_empty() || suffix.starts_with(['e', 'E']),
            "invalid percentage threshold unit"
        );
        let (numerator, denominator) =
            scale_decimal(numerator, denominator, decimal_exponent(suffix)?)?;
        let denominator = denominator
            .checked_mul(100)
            .context("percentage threshold precision overflow")?;
        ensure!(
            numerator <= denominator,
            "eviction percentage exceeds 100 percent"
        );
        numerator
            .checked_mul(u128::from(capacity))
            .context("percentage threshold calculation overflow")?
            .div_ceil(denominator)
    } else {
        let (numerator, denominator, suffix) = number(input)?;
        let binary_exponent = match suffix {
            "Ki" => Some(10),
            "Mi" => Some(20),
            "Gi" => Some(30),
            "Ti" => Some(40),
            "Pi" => Some(50),
            "Ei" => Some(60),
            _ => None,
        };
        let (numerator, denominator) = if let Some(exponent) = binary_exponent {
            (
                numerator
                    .checked_mul(1_u128 << exponent)
                    .context("binary eviction quantity overflow")?,
                denominator,
            )
        } else {
            scale_decimal(numerator, denominator, decimal_exponent(suffix)?)?
        };
        numerator.div_ceil(denominator)
    };
    u64::try_from(bytes).context("eviction byte threshold exceeds its representable range")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eviction_thresholds_use_live_capacity_and_exact_quantities() {
        assert_eq!(threshold_bytes("5%", 1001).unwrap(), 51);
        assert_eq!(threshold_bytes("0.25%", 1001).unwrap(), 3);
        assert_eq!(threshold_bytes("1.5Gi", 1).unwrap(), 1610612736);
        assert_eq!(threshold_bytes("128Mi", 1).unwrap(), 134217728);
        assert_eq!(threshold_bytes("1e6", 1).unwrap(), 1000000);
        assert_eq!(threshold_bytes("1.5G", 1).unwrap(), 1500000000);
        assert_eq!(threshold_bytes("5m", 1).unwrap(), 1);
        assert_eq!(threshold_bytes("0", 1).unwrap(), 0);
        for invalid in [
            "-1",
            "101%",
            "foo",
            "1..2Mi",
            "1e999",
            "18446744073709551616",
            "1Gi%",
            "",
        ] {
            assert!(threshold_bytes(invalid, 1000).is_err(), "{invalid}");
        }
    }

    #[test]
    fn capacity_includes_minimum_reclaim_and_peak_without_overflow() {
        let measurement = Capacity::measure(160, 1000, "5%", "10%", 20).unwrap();
        assert_eq!(measurement.required, 170);
        assert!(!measurement.sufficient());
        assert!(
            Capacity::measure(170, 1000, "5%", "10%", 20)
                .unwrap()
                .sufficient()
        );
        assert!(Capacity::measure(1001, 1000, "0", "0", 0).is_err());
        assert!(Capacity::measure(100, 100, "5%", "10%", u64::MAX).is_err());
    }
}
