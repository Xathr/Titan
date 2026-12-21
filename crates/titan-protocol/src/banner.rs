//! The logo Titan and Titan Proxy print once at start-up: their long logos,
//! drawn in blocks for the console.

/// The letters, five blocks high (`#` a block).
fn letter(c: char) -> [&'static str; 5] {
    match c {
        'T' => ["#####", "..#..", "..#..", "..#..", "..#.."],
        'I' => ["#", "#", "#", "#", "#"],
        'A' => [".###.", "#...#", "#####", "#...#", "#...#"],
        'N' => ["#...#", "##..#", "#.#.#", "#..##", "#...#"],
        'P' => ["####.", "#...#", "####.", "#....", "#...."],
        'R' => ["####.", "#...#", "####.", "#..#.", "#...#"],
        'O' => [".###.", "#...#", "#...#", "#...#", ".###."],
        'X' => ["#...#", ".#.#.", "..#..", ".#.#.", "#...#"],
        _ => ["#...#", ".#.#.", "..#..", "..#..", "..#.."],
    }
}

/// The mark: its two wings (`a` the lit one, `b` the other) and the stem below (`c`, `d`).
const MARK: [&str; 5] = ["aaaa.bbbb", ".aaa.bbb.", "...c.d...", "...c.d...", "....cd..."];

type Rgb = (u8, u8, u8);

const ORANGE: Rgb = (0xf5, 0x87, 0x3a);
/// The mark's four shades: Titan's in orange, the proxy's in blue.
const TITAN_MARK: [Rgb; 4] = [(0xff, 0xc8, 0x96), (0xf5, 0x87, 0x3a), (0xc9, 0x54, 0x1a), (0x6e, 0x25, 0x08)];
const PROXY_MARK: [Rgb; 4] = [(0xb8, 0xee, 0xf9), (0x4f, 0xb8, 0xd2), (0x24, 0x80, 0x9a), (0x0f, 0x43, 0x52)];
const TEAL: Rgb = (0x0f, 0x43, 0x52);

/// The logo, line by line, with `info` beside its second and third lines.
/// Without `colour` the blocks are drawn plain.
pub fn lines(proxy: bool, colour: bool, info: [&str; 2]) -> Vec<String> {
    // Each line as cells: a colour, or none for a gap.
    let mut rows: Vec<Vec<Option<Rgb>>> = vec![Vec::new(); 5];
    let word = |rows: &mut Vec<Vec<Option<Rgb>>>, text: &str, rgb: Rgb| {
        for (i, c) in text.chars().enumerate() {
            for (r, row) in rows.iter_mut().enumerate() {
                if i > 0 {
                    row.push(None);
                }
                row.extend(letter(c)[r].chars().map(|b| (b == '#').then_some(rgb)));
            }
        }
    };
    let gap = |rows: &mut Vec<Vec<Option<Rgb>>>| rows.iter_mut().for_each(|row| row.extend([None; 3]));
    word(&mut rows, "TITAN", ORANGE);
    gap(&mut rows);
    let shades = if proxy { PROXY_MARK } else { TITAN_MARK };
    for (row, mark) in rows.iter_mut().zip(MARK) {
        row.extend(mark.chars().map(|c| "abcd".find(c).map(|i| shades[i])));
    }
    if proxy {
        gap(&mut rows);
        word(&mut rows, "PROXY", TEAL);
    }
    rows.iter()
        .enumerate()
        .map(|(r, row)| {
            let mut line = String::new();
            let mut now: Option<Rgb> = None;
            for cell in row {
                match cell {
                    Some(rgb) => {
                        if colour && now != Some(*rgb) {
                            line.push_str(&format!("\x1b[38;2;{};{};{}m", rgb.0, rgb.1, rgb.2));
                            now = Some(*rgb);
                        }
                        line.push('█');
                    }
                    None => line.push(' '),
                }
            }
            if colour && now.is_some() {
                line.push_str("\x1b[0m");
            }
            if let Some(text) = r.checked_sub(1).and_then(|i| info.get(i)) {
                line.push_str("   ");
                line.push_str(text);
            }
            line.trim_end().to_owned()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_reads_titan_and_proxy() {
        let plain = lines(true, false, ["server", "version"]);
        assert_eq!(plain.len(), 5);
        assert_eq!(plain[0], "█████ █ █████  ███  █   █   ████ ████   ████  ████   ███  █   █ █   █");
        assert!(plain[1].ends_with("   server") && plain[2].ends_with("   version"));
        let titan = lines(false, true, ["", ""]);
        assert!(titan[0].starts_with("\x1b[38;2;245;135;58m█████") && !titan[0].contains("████  ████"));
    }
}
