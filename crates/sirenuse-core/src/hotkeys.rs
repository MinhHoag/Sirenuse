//! Shared keyboard binding parsing, validation, and canonical formatting.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ParsedBinding {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub vk: Option<u32>,
}

impl ParsedBinding {
    pub fn has_modifiers(&self) -> bool {
        self.ctrl || self.alt || self.shift || self.win
    }

    pub fn is_valid_global(&self) -> bool {
        self.vk.is_some_and(|vk| self.has_modifiers() || is_function_key(vk))
    }

    pub fn is_valid_hold(&self) -> bool {
        self.has_modifiers() || self.vk.is_some()
    }

    pub fn is_valid_window(&self) -> bool {
        self.vk.is_some()
    }
}

pub fn is_function_key(vk: u32) -> bool {
    (0x70..=0x87).contains(&vk)
}

pub fn parse_binding(combo: &str) -> Option<ParsedBinding> {
    let trimmed = combo.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut b = ParsedBinding::default();
    for raw in trimmed.split('+') {
        let part = raw.trim();
        if part.is_empty() {
            return None;
        }
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => b.ctrl = true,
            "alt" => b.alt = true,
            "shift" => b.shift = true,
            "win" => b.win = true,
            key if b.vk.is_none() => b.vk = Some(parse_key(key)?),
            _ => return None,
        }
    }
    (b.has_modifiers() || b.vk.is_some()).then_some(b)
}

fn parse_key(k: &str) -> Option<u32> {
    let vk = match k {
        "space" => 0x20,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "backspace" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "-" | "minus" => 0xBD,
        "=" | "equals" => 0xBB,
        "[" => 0xDB,
        "]" => 0xDD,
        ";" => 0xBA,
        "'" => 0xDE,
        "," => 0xBC,
        "." => 0xBE,
        "/" => 0xBF,
        "`" => 0xC0,
        "\\" => 0xDC,
        _ => {
            let bytes = k.as_bytes();
            if bytes.len() == 1 && bytes[0].is_ascii_alphanumeric() {
                bytes[0].to_ascii_uppercase() as u32
            } else if let Some(n) = k.strip_prefix('f').and_then(|s| s.parse::<u32>().ok())
                && (1..=24).contains(&n)
            {
                0x70 + n - 1
            } else {
                return None;
            }
        }
    };
    Some(vk)
}

fn key_name(vk: u32) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        0x20 => "Space".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x08 => "Backspace".into(),
        0x2E => "Delete".into(),
        0x2D => "Insert".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0xBD => "-".into(),
        0xBB => "=".into(),
        0xDB => "[".into(),
        0xDD => "]".into(),
        0xBA => ";".into(),
        0xDE => "'".into(),
        0xBC => ",".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xC0 => "`".into(),
        0xDC => "\\".into(),
        _ => String::new(),
    }
}

pub fn format_binding(b: ParsedBinding) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(5);
    if b.ctrl {
        parts.push("Ctrl".into());
    }
    if b.alt {
        parts.push("Alt".into());
    }
    if b.shift {
        parts.push("Shift".into());
    }
    if b.win {
        parts.push("Win".into());
    }
    if let Some(vk) = b.vk {
        let name = key_name(vk);
        if !name.is_empty() {
            parts.push(name);
        }
    }
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modifiers_fkeys_named_keys_and_modifier_only() {
        let b = parse_binding("ctrl + shift + f5").unwrap();
        assert!(b.ctrl && b.shift && !b.alt && !b.win);
        assert_eq!(b.vk, Some(0x74));
        assert!(b.is_valid_global());
        assert_eq!(format_binding(b), "Ctrl+Shift+F5");

        let f11 = parse_binding("f11").unwrap();
        assert!(f11.is_valid_global() && f11.is_valid_window());
        assert_eq!(format_binding(f11), "F11");

        let space = parse_binding("space").unwrap();
        assert!(!space.is_valid_global() && space.is_valid_window() && space.is_valid_hold());
        assert_eq!(format_binding(space), "Space");

        let hold = parse_binding("shift + control").unwrap();
        assert!(!hold.is_valid_global() && !hold.is_valid_window() && hold.is_valid_hold());
        assert_eq!(format_binding(hold), "Ctrl+Shift");

        assert_eq!(format_binding(parse_binding("alt+minus").unwrap()), "Alt+-");
        assert_eq!(format_binding(parse_binding("win+0").unwrap()), "Win+0");
    }

    #[test]
    fn rejects_invalid_and_empty_inputs() {
        for bad in ["", "   ", "Alt+", "+I", "Alt+I+L", "Alt+F25", "Alt+Bogus"] {
            assert_eq!(parse_binding(bad), None, "expected None for {bad:?}");
        }
    }

    #[test]
    fn roundtrips_named_punctuation_and_navigation_keys() {
        for combo in [
            "Tab", "Enter", "Backspace", "Delete", "Insert", "Home", "End", "PageUp", "PageDown",
            "Left", "Up", "Right", "Down", "-", "=", "[", "]", ";", "'", ",", ".", "/", "`", "\\",
        ] {
            let parsed = parse_binding(combo).unwrap();
            assert_eq!(format_binding(parsed), combo);
        }
    }
}
