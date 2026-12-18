//! The month on the panel: which weekday each day falls on, today, and the national holidays,
//! all worked out here, with no list of events and nothing read from the network.

/// Days since 1970-01-01 of a date in the Gregorian calendar.
fn days(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 0 = Sunday … 6 = Saturday.
pub fn weekday(y: i32, m: u32, d: u32) -> u32 {
    // 1970-01-01 was a Thursday.
    (days(y, m, d) + 4).rem_euclid(7) as u32
}

pub fn days_in(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

/// Easter Sunday (month, day), by the algorithm of Meeus, Jones and Butcher.
fn easter(y: i32) -> (u32, u32) {
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let (d, e) = (b / 4, b % 4);
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let (i, k) = (c / 4, c % 4);
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = (h + l - 7 * m + 114) % 31 + 1;
    (month as u32, day as u32)
}

/// The days of the month that are national holidays in Brazil. Carnival and Corpus Christi are
/// "ponto facultativo", not holidays by law, so they are not marked. 20 November became a
/// national holiday in 2024.
pub fn holidays(y: i32, m: u32) -> Vec<u32> {
    let mut all: Vec<(u32, u32)> = vec![
        (1, 1),
        (4, 21),
        (5, 1),
        (9, 7),
        (10, 12),
        (11, 2),
        (11, 15),
        (12, 25),
    ];
    if y >= 2024 {
        all.push((11, 20));
    }
    // Good Friday, two days before Easter.
    let (em, ed) = easter(y);
    let good_friday = days(y, em, ed) - 2;
    for (hm, hd) in (1..=12u32).flat_map(|mm| (1..=days_in(y, mm)).map(move |dd| (mm, dd))) {
        if days(y, hm, hd) == good_friday {
            all.push((hm, hd));
        }
    }
    let mut out: Vec<u32> = all
        .into_iter()
        .filter(|(mm, _)| *mm == m)
        .map(|(_, d)| d)
        .collect();
    out.sort_unstable();
    out
}

pub const MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];

/// The month before (-1) or after (+1).
pub fn shift(y: i32, m: u32, by: i32) -> (i32, u32) {
    let n = y * 12 + (m as i32 - 1) + by;
    (n.div_euclid(12), n.rem_euclid(12) as u32 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekdays_are_right() {
        assert_eq!(weekday(1970, 1, 1), 4);
        assert_eq!(weekday(2026, 12, 18), 5); // Friday
        assert_eq!(weekday(2024, 2, 29), 4); // Thursday
    }

    #[test]
    fn easter_is_right() {
        assert_eq!(easter(2024), (3, 31));
        assert_eq!(easter(2025), (4, 20));
        assert_eq!(easter(2026), (4, 5));
    }

    #[test]
    fn holidays_of_the_month() {
        assert_eq!(holidays(2026, 4), vec![3, 21]); // Good Friday and Tiradentes
        assert_eq!(holidays(2026, 12), vec![25]);
        assert_eq!(holidays(2026, 11), vec![2, 15, 20]);
        assert_eq!(holidays(2023, 11), vec![2, 15]);
    }

    #[test]
    fn months_shift_over_the_year() {
        assert_eq!(shift(2026, 12, 1), (2027, 1));
        assert_eq!(shift(2026, 1, -1), (2025, 12));
        assert_eq!(days_in(2024, 2), 29);
        assert_eq!(days_in(2100, 2), 28);
    }
}
