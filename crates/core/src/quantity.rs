//! Kubernetes quantities such as `500m`, `2`, `512Mi` and `10G`.

/// A CPU quantity in cores: `500m` is 0.5, `2` is 2.
pub fn cores(text: &str) -> Option<f64> {
    let text = text.trim();
    match text.strip_suffix('m') {
        Some(milli) => milli.parse::<f64>().ok().map(|value| value / 1000.0),
        None => text.parse::<f64>().ok(),
    }
}

/// A size in GiB: `512Mi` is 0.5, `10Gi` is 10, `10G` is about 9.31.
pub fn gibibytes(text: &str) -> Option<f64> {
    const SUFFIXES: [(&str, f64); 12] = [
        ("Ki", 1024.0),
        ("Mi", 1024.0 * 1024.0),
        ("Gi", 1024.0 * 1024.0 * 1024.0),
        ("Ti", 1024.0 * 1024.0 * 1024.0 * 1024.0),
        ("Pi", 1024.0 * 1024.0 * 1024.0 * 1024.0 * 1024.0),
        ("Ei", 1024.0 * 1024.0 * 1024.0 * 1024.0 * 1024.0 * 1024.0),
        ("k", 1e3),
        ("K", 1e3),
        ("M", 1e6),
        ("G", 1e9),
        ("T", 1e12),
        ("P", 1e15),
    ];
    let text = text.trim();
    let gib = 1024.0 * 1024.0 * 1024.0;
    for (suffix, factor) in SUFFIXES {
        if let Some(number) = text.strip_suffix(suffix) {
            return number.parse::<f64>().ok().map(|value| value * factor / gib);
        }
    }
    text.parse::<f64>().ok().map(|bytes| bytes / gib)
}

/// Reads a JSON value that holds a quantity as a string or a number, with `parse` for strings.
pub fn from_value(value: &serde_json::Value, parse: fn(&str) -> Option<f64>) -> Option<f64> {
    match value {
        serde_json::Value::String(text) => parse(text),
        serde_json::Value::Number(number) => number.as_f64(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_cpu() {
        assert_eq!(cores("500m"), Some(0.5));
        assert_eq!(cores("2"), Some(2.0));
        assert_eq!(cores("x"), None);
    }

    #[test]
    fn reads_sizes() {
        assert_eq!(gibibytes("512Mi"), Some(0.5));
        assert_eq!(gibibytes("10Gi"), Some(10.0));
        assert!(gibibytes("10G").is_some_and(|value| (value - 9.313).abs() < 0.01));
        assert_eq!(gibibytes("1Ti"), Some(1024.0));
    }
}
