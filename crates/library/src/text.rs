//! Text as it is searched and as it is shown.

/// Lower case, without accents, so that `Mononoké` answers to `mononoke`.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => out.push('a'),
            'ç' | 'ć' | 'č' => out.push('c'),
            'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => out.push('e'),
            'ì'..='ï' | 'ī' | 'į' => out.push('i'),
            'ñ' | 'ń' | 'ň' => out.push('n'),
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => out.push('o'),
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'š' | 'ś' => out.push('s'),
            'ž' | 'ź' | 'ż' => out.push('z'),
            'ł' => out.push('l'),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            'ß' => out.push_str("ss"),
            '’' => out.push('\''),
            // Combining marks, for text that comes decomposed.
            '\u{300}'..='\u{36f}' => {}
            _ => out.push(c),
        }
    }
    out
}

/// `2:42`, or `1:12:05` past an hour.
pub fn clock(seconds: f32) -> String {
    let s = seconds.max(0.) as u32;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// `53 min`, or `1 h 33`.
pub fn length(minutes: f32) -> String {
    match minutes.round().max(0.) as u32 {
        m if m < 60 => format!("{m} min"),
        m => format!("{} h {:02}", m / 60, m % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_ignores_case_and_accents() {
        assert_eq!(fold("Princesse Mononoké"), "princesse mononoke");
        assert_eq!(fold("L’Œuvre"), "l'oeuvre");
        assert_eq!(fold("e\u{301}te\u{301}"), "ete");
    }

    #[test]
    fn times() {
        assert_eq!((clock(162.9), clock(4325.)), ("2:42".into(), "1:12:05".into()));
        assert_eq!((length(9.5), length(93.), length(59.6)), ("10 min".into(), "1 h 33".into(), "1 h 00".into()));
    }
}
