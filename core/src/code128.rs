//! Code 128 barcodes for shipping labels and packing slips: a small encoder
//! that gives the bars to draw (the screen draws them as SVG). Texts of
//! digits only, of even length, use code set C (two digits a symbol);
//! everything else code set B (printable ASCII).

/// The bar and space widths of every symbol value (0–105), in modules,
/// starting with a bar.
const PATTERNS: [&str; 106] = [
    "212222", "222122", "222221", "121223", "121322", "131222", "122213", "122312", "132212", "221213", //
    "221312", "231212", "112232", "122132", "122231", "113222", "123122", "123221", "223211", "221132", //
    "221231", "213212", "223112", "312131", "311222", "321122", "321221", "312212", "322112", "322211", //
    "212123", "212321", "232121", "111323", "131123", "131321", "112313", "132113", "132311", "211313", //
    "231113", "231311", "112133", "112331", "132131", "113123", "113321", "133121", "313121", "211331", //
    "231131", "213113", "213311", "213131", "311123", "311321", "331121", "312113", "312311", "332111", //
    "314111", "221411", "431111", "111224", "111422", "121124", "121421", "141122", "141221", "112214", //
    "112412", "122114", "122411", "142112", "142211", "241211", "221114", "413111", "241112", "134111", //
    "111242", "121142", "121241", "114212", "124112", "124211", "411212", "421112", "421211", "212141", //
    "214121", "412121", "111143", "111341", "131141", "114113", "114311", "411113", "411311", "113141", //
    "114131", "311141", "411131", "211412", "211214", "211232",
];

/// The stop symbol (with its final bar).
const STOP: &str = "2331112";

const START_B: u8 = 104;
const START_C: u8 = 105;

/// The longest text encoded (a label stays readable for a scanner).
pub const MAX_LEN: usize = 80;

/// The symbol values of `text`: the start code, the data and the check
/// value (the stop symbol is not a value). `None`: empty, too long, or a
/// character Code 128 B cannot carry (outside printable ASCII).
pub fn symbols(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_LEN {
        return None;
    }
    let mut values = if bytes.len().is_multiple_of(2) && bytes.iter().all(u8::is_ascii_digit) {
        let mut v = vec![START_C];
        v.extend(bytes.chunks(2).map(|pair| (pair[0] - b'0') * 10 + (pair[1] - b'0')));
        v
    } else {
        if !bytes.iter().all(|b| (32..=126).contains(b)) {
            return None;
        }
        let mut v = vec![START_B];
        v.extend(bytes.iter().map(|b| b - 32));
        v
    };
    values.push(checksum(&values));
    Some(values)
}

/// The check value of a start code and data: the start value plus each
/// data value times its position (from 1), modulo 103.
pub fn checksum(values: &[u8]) -> u8 {
    let sum: usize = values.iter().enumerate().map(|(i, v)| i.max(1) * usize::from(*v)).sum();
    (sum % 103) as u8
}

/// The widths of the bars and spaces of `text` in modules, from the start
/// code to the stop's final bar, beginning with a bar (no quiet zone).
pub fn widths(text: &str) -> Option<Vec<u8>> {
    let values = symbols(text)?;
    let mut out = Vec::with_capacity(values.len() * 6 + STOP.len());
    for v in values {
        let pattern = PATTERNS.get(usize::from(v))?;
        out.extend(pattern.bytes().map(|b| b - b'0'));
    }
    out.extend(STOP.bytes().map(|b| b - b'0'));
    Some(out)
}

/// The bars of `text` as `(x, width)` in modules, and the width of the
/// whole code. Leave a quiet zone of 10 modules on each side when drawing.
pub fn bars(text: &str) -> Option<(Vec<(u32, u32)>, u32)> {
    let w = widths(text)?;
    let mut x = 0u32;
    let mut out = Vec::with_capacity(w.len() / 2 + 1);
    for (i, width) in w.into_iter().enumerate() {
        let width = u32::from(width);
        if i.is_multiple_of(2) {
            out.push((x, width));
        }
        x += width;
    }
    Some((out, x))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_symbol_is_eleven_modules_with_an_even_bar_width() {
        let mut seen = std::collections::HashSet::new();
        for p in PATTERNS {
            let w: Vec<u32> = p.bytes().map(|b| u32::from(b - b'0')).collect();
            assert_eq!(w.iter().sum::<u32>(), 11, "{p}");
            assert_eq!((w[0] + w[2] + w[4]) % 2, 0, "{p}: bars must be even");
            assert!(seen.insert(p), "{p} twice");
        }
        assert_eq!(STOP.bytes().map(|b| u32::from(b - b'0')).sum::<u32>(), 13);
    }

    #[test]
    fn check_values_of_known_codes() {
        // Start B (104) + P·1 + J·2 + J·3 + 1·4 + 2·5 + 3·6 + C·7 = 879 → 879 mod 103 = 55.
        assert_eq!(symbols("PJJ123C"), Some(vec![104, 48, 42, 42, 17, 18, 19, 35, 55]));
        // Digits in pairs (code set C): 105 + 12 + 34·2 + 56·3 = 353 → 44.
        assert_eq!(symbols("123456"), Some(vec![105, 12, 34, 56, 44]));
        // An odd number of digits is written in code set B.
        assert_eq!(symbols("12345").map(|v| v[0]), Some(START_B));
        assert_eq!(checksum(&[104, 36, 46, 13, 16, 16, 16, 17, 18]), 53, "DN-00012");
    }

    #[test]
    fn bars_cover_the_whole_code() {
        let (bars, width) = bars("DN-00012").unwrap();
        // Start, 8 characters, check value: 10 symbols of 11 modules, and the stop (13).
        assert_eq!(width, 10 * 11 + 13);
        assert_eq!(bars.len(), 10 * 3 + 4);
        assert_eq!(bars[0], (0, 2), "start B begins with a bar of 2");
        let (x, w) = *bars.last().unwrap();
        assert_eq!(x + w, width, "it ends with the stop's final bar");
    }

    #[test]
    fn what_cannot_be_encoded() {
        assert_eq!(symbols(""), None);
        assert_eq!(symbols("Größe"), None);
        assert_eq!(symbols("tab\there"), None);
        assert_eq!(symbols(&"9".repeat(MAX_LEN + 2)), None);
    }
}
