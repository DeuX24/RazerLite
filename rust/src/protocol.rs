pub const DPIS: [u16; 4] = [450, 900, 1800, 3500];
pub const RATES: [u16; 3] = [125, 500, 1000];
pub const EFFECTS: [&str; 6] = [
    "Static",
    "Spectrum",
    "Wave left",
    "Wave right",
    "Breathing",
    "Off",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mouse {
    pub dpi: u16,
    pub rate: u16,
    pub scroll: bool,
    pub logo: bool,
}

impl Default for Mouse {
    fn default() -> Self {
        Self {
            dpi: 1800,
            rate: 1000,
            scroll: true,
            logo: true,
        }
    }
}

pub fn mouse_report(m: Mouse, report_id: u8) -> Option<[u8; 4]> {
    let dpi = match m.dpi {
        450 => 4,
        900 => 3,
        1800 => 2,
        3500 => 1,
        _ => return None,
    };
    let rate = match m.rate {
        125 => 3,
        500 => 2,
        1000 => 1,
        _ => return None,
    };
    Some([
        report_id,
        u8::from(m.logo) | (u8::from(m.scroll) << 1),
        dpi,
        rate,
    ])
}

pub fn lighting(
    effect: usize,
    brightness: u8,
    rgb: [u8; 3],
) -> Option<([u8; 91], Option<[u8; 91]>)> {
    let [r, g, b] = rgb;
    let args: &[u8] = match effect {
        0 => &[6, r, g, b],
        1 => &[4],
        2 => &[1, 2],
        3 => &[1, 1],
        4 => &[3, 1, r, g, b, 0, 0],
        5 => &[0],
        _ => return None,
    };
    let brightness = ((u16::from(brightness.min(100)) * 255 + 50) / 100) as u8;
    Some((
        chroma(0x0A, args),
        (effect != 5).then(|| chroma(0x03, &[1, 5, brightness])),
    ))
}

fn chroma(command: u8, args: &[u8]) -> [u8; 91] {
    let mut report = [0; 91];
    report[2] = 0x1F;
    report[6] = args.len() as u8;
    report[7] = 3;
    report[8] = command;
    report[9..9 + args.len()].copy_from_slice(args);
    report[89] = report[3..89].iter().fold(0, |crc, v| crc ^ v);
    report
}

pub const FLIGHT_REQUEST: [u8; 20] = [
    0x21, 0xFF, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub mv: u16,
    pub level: Option<u8>,
}

pub fn flight_reply(raw: &[u8]) -> Option<Battery> {
    let p = if raw.first() == Some(&0) {
        &raw[1..]
    } else {
        raw
    };
    if !matches!(p.len(), 15 | 20) || p[..3] != FLIGHT_REQUEST[..3] {
        return None;
    }
    let mv = u16::from_be_bytes([p[3], p[4]]);
    if !(3000..=5000).contains(&mv) {
        return None;
    }
    let v = f64::from(mv);
    // Voltage estimate rather than a percentage reported by the headset.
    let estimate = if mv <= 3648 {
        0.00125 * v
    } else if mv > 3975 {
        100.0
    } else {
        2.547505e-8 * v.powi(4) - 3.900299e-4 * v.powi(3) + 2.238321 * v.powi(2) - 5706.256 * v
            + 5452299.0
    };
    Some(Battery {
        mv,
        level: (mv <= 4107).then(|| estimate.round_ties_even().clamp(0.0, 100.0) as u8),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dpi_only_replaces_the_dpi_byte() {
        assert_eq!(DPIS, [450, 900, 1800, 3500]);
        assert_eq!(RATES, [125, 500, 1000]);
        let saved = Mouse {
            dpi: 900,
            rate: 500,
            scroll: false,
            logo: true,
        };
        let next = Mouse { dpi: 3500, ..saved };
        assert_eq!(mouse_report(saved, 0x10), Some([0x10, 1, 3, 2]));
        assert_eq!(mouse_report(next, 0x10), Some([0x10, 1, 1, 2]));
        assert_eq!(mouse_report(Mouse { dpi: 440, ..saved }, 0), None);
    }
    #[test]
    fn cloud_flight_filters_short_or_unrelated_reports() {
        let mut p = FLIGHT_REQUEST;
        p[3..5].copy_from_slice(&3952_u16.to_be_bytes());
        assert_eq!(
            flight_reply(&p),
            Some(Battery {
                mv: 3952,
                level: Some(93)
            })
        );
        assert_eq!(flight_reply(&[&[0], &p[..]].concat()), flight_reply(&p));
        assert!(flight_reply(&p[..14]).is_none());
        p[3..5].copy_from_slice(&4108_u16.to_be_bytes());
        assert_eq!(flight_reply(&p).unwrap().level, None);
        p[0] = 0x22;
        assert!(flight_reply(&p).is_none());
    }
    #[test]
    fn keyboard_report_is_checksummed_and_off_does_not_set_brightness() {
        assert_eq!(EFFECTS[5], "Off");
        let (p, off) = lighting(5, 75, [3, 4, 5]).unwrap();
        assert_eq!(p[89], p[3..89].iter().fold(0, |c, v| c ^ v));
        assert_eq!(&p[6..10], &[1, 3, 10, 0]);
        assert!(off.is_none());
        assert_eq!(lighting(0, 50, [0; 3]).unwrap().1.unwrap()[11], 128);
    }
}
