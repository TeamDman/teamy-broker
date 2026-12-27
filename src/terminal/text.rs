/// Escape untrusted terminal controls and bidirectional formatting characters.
#[must_use]
pub fn escape_terminal_text(input: &str) -> String {
    let mut output = String::new();
    for ch in input.chars() {
        if (ch.is_control() && ch != '\n' && ch != '\t')
            || matches!(
                ch,
                '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            )
        {
            output.extend(ch.escape_unicode());
        } else {
            output.push(ch);
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_ansi_and_bidi_controls_while_preserving_plain_text() {
        let escaped = escape_terminal_text("ok \x1b[31mred\u{202e}txt\n\t");
        assert!(!escaped.contains('\x1b'));
        assert!(!escaped.contains('\u{202e}'));
        assert!(escaped.contains("ok "));
        assert!(escaped.ends_with("\n\t"));
    }
}
