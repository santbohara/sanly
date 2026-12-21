//! Unit conversion, such as `10 km to mi` or `5 ropani to m2`.

use super::calc;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Length,
    Mass,
    Area,
    Volume,
    Data,
    Speed,
    Time,
    Temperature,
}

/// `(names, kind, size in the kind's base unit)`
const UNITS: &[(&[&str], Kind, f64)] = &[
    (&["mm"], Kind::Length, 0.001),
    (&["cm"], Kind::Length, 0.01),
    (
        &["m", "meter", "meters", "metre", "metres"],
        Kind::Length,
        1.0,
    ),
    (&["km", "kms"], Kind::Length, 1000.0),
    (&["in", "inch", "inches"], Kind::Length, 0.0254),
    (&["ft", "foot", "feet"], Kind::Length, 0.3048),
    (&["yd", "yard", "yards"], Kind::Length, 0.9144),
    (&["mi", "mile", "miles"], Kind::Length, 1609.344),
    (&["mg"], Kind::Mass, 0.000_001),
    (&["g", "gram", "grams"], Kind::Mass, 0.001),
    (&["kg", "kgs"], Kind::Mass, 1.0),
    (&["t", "tonne", "tonnes"], Kind::Mass, 1000.0),
    (&["oz", "ounce", "ounces"], Kind::Mass, 0.028_349_523_125),
    (&["lb", "lbs", "pound", "pounds"], Kind::Mass, 0.453_592_37),
    (&["tola"], Kind::Mass, 0.011_663_8),
    (&["m2", "sqm"], Kind::Area, 1.0),
    (&["km2", "sqkm"], Kind::Area, 1_000_000.0),
    (&["ft2", "sqft"], Kind::Area, 0.092_903_04),
    (&["acre", "acres"], Kind::Area, 4_046.856_422_4),
    (&["hectare", "hectares", "ha"], Kind::Area, 10_000.0),
    // Land units of Nepal: the hill system, then the plains system.
    (&["ropani"], Kind::Area, 508.737_047_04),
    (&["aana", "anna"], Kind::Area, 31.796_065_44),
    (&["paisa"], Kind::Area, 7.949_016_36),
    (&["daam", "dam"], Kind::Area, 1.987_254_09),
    (&["bigha"], Kind::Area, 6_772.631_616),
    (&["kattha"], Kind::Area, 338.631_580_8),
    (&["dhur"], Kind::Area, 16.931_579_04),
    (&["ml"], Kind::Volume, 0.001),
    (
        &["l", "liter", "liters", "litre", "litres"],
        Kind::Volume,
        1.0,
    ),
    (&["gal", "gallon", "gallons"], Kind::Volume, 3.785_411_784),
    (&["cup", "cups"], Kind::Volume, 0.236_588_236_5),
    (&["floz"], Kind::Volume, 0.029_573_529_562_5),
    (&["b", "byte", "bytes"], Kind::Data, 1.0),
    (&["kb"], Kind::Data, 1e3),
    (&["mb"], Kind::Data, 1e6),
    (&["gb"], Kind::Data, 1e9),
    (&["tb"], Kind::Data, 1e12),
    (&["kib"], Kind::Data, 1024.0),
    (&["mib"], Kind::Data, 1_048_576.0),
    (&["gib"], Kind::Data, 1_073_741_824.0),
    (&["tib"], Kind::Data, 1_099_511_627_776.0),
    (&["m/s", "mps"], Kind::Speed, 1.0),
    (&["km/h", "kmh", "kph"], Kind::Speed, 1.0 / 3.6),
    (&["mph"], Kind::Speed, 0.447_04),
    (&["knot", "knots"], Kind::Speed, 0.514_444_444_444),
    (&["s", "sec", "secs", "seconds"], Kind::Time, 1.0),
    (&["min", "mins", "minutes"], Kind::Time, 60.0),
    (&["h", "hr", "hrs", "hour", "hours"], Kind::Time, 3600.0),
    (&["day", "days"], Kind::Time, 86_400.0),
    (&["week", "weeks"], Kind::Time, 604_800.0),
    (&["c", "celsius"], Kind::Temperature, 0.0),
    (&["f", "fahrenheit"], Kind::Temperature, 1.0),
    (&["k", "kelvin"], Kind::Temperature, 2.0),
];

fn unit(name: &str) -> Option<(&'static str, Kind, f64)> {
    let name = name.trim().trim_start_matches('°').replace('²', "2");
    UNITS
        .iter()
        .find(|(names, _, _)| names.contains(&name.as_str()))
        .map(|&(names, kind, size)| (names[0], kind, size))
}

fn to_celsius(value: f64, scale: f64) -> f64 {
    match scale as u8 {
        1 => (value - 32.0) * 5.0 / 9.0,
        2 => value - 273.15,
        _ => value,
    }
}

fn from_celsius(value: f64, scale: f64) -> f64 {
    match scale as u8 {
        1 => value * 9.0 / 5.0 + 32.0,
        2 => value + 273.15,
        _ => value,
    }
}

/// The answer to `<amount> <unit> to <unit>`, with its unit.
pub fn convert(query: &str) -> Option<String> {
    let query = query.trim().to_lowercase();
    let (left, target) = [" to ", " in ", " -> ", " = "]
        .iter()
        .find_map(|join| query.rsplit_once(join))?;
    // The unit is what follows the number: "10km", "1,5 ft", "2*3 m".
    let left = left.trim();
    let split = UNITS
        .iter()
        .flat_map(|(names, _, _)| names.iter())
        .filter(|name| left.ends_with(*name))
        .filter_map(|name| {
            let amount = left[..left.len() - name.len()]
                .trim_end()
                .trim_end_matches('°')
                .trim_end();
            let value =
                calc::evaluate(amount).or_else(|| amount.replace(',', "").parse::<f64>().ok())?;
            Some((name.len(), *name, value))
        })
        .max_by_key(|&(len, _, _)| len)?;
    let (_, from_name, amount) = split;
    let (_, from_kind, from_size) = unit(from_name)?;
    let (to_name, to_kind, to_size) = unit(target)?;
    if from_kind != to_kind {
        return None;
    }
    let value = if from_kind == Kind::Temperature {
        from_celsius(to_celsius(amount, from_size), to_size)
    } else {
        amount * from_size / to_size
    };
    if !value.is_finite() {
        return None;
    }
    // Six decimals are plenty for a measurement.
    let rounded = (value * 1e6).round() / 1e6;
    let value = if rounded == 0.0 { value } else { rounded };
    Some(format!("{} {to_name}", calc::format(value)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_between_units_of_one_kind() {
        assert_eq!(convert("10 km to mi").as_deref(), Some("6.213712 mi"));
        assert_eq!(convert("10km in m").as_deref(), Some("10000 m"));
        assert_eq!(convert("212 f to c").as_deref(), Some("100 c"));
        assert_eq!(convert("1 ropani to aana").as_deref(), Some("16 aana"));
        assert_eq!(convert("1 bigha to kattha").as_deref(), Some("20 kattha"));
        assert_eq!(convert("5 in to cm").as_deref(), Some("12.7 cm"));
        assert_eq!(convert("1 gib to mib").as_deref(), Some("1024 mib"));
        assert_eq!(convert("2*3 min to s").as_deref(), Some("360 s"));
    }

    #[test]
    fn rejects_what_is_not_a_conversion() {
        for query in [
            "10 km to kg",
            "km to mi",
            "open in code",
            "10 to 20",
            "10 xx to m",
        ] {
            assert_eq!(convert(query), None, "{query}");
        }
    }
}
