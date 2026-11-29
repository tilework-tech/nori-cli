//! The log of delivered prompts that tests poll while the agent appends to it.

use std::io::Write;

/// Append `text` to `log` as one JSON string followed by a newline, in a
/// single write. `serde_json`'s `Display` writes a string in pieces, so a
/// `writeln!` straight to the file lets a reader see a lone `"`.
pub(crate) fn append(log: &mut impl Write, text: &str) -> std::io::Result<()> {
    let line = format!("{}\n", serde_json::Value::String(text.to_owned()));
    log.write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use std::io::Write;

    /// Records each `write` call, as a reader polling a file could see
    /// the file between any two of them.
    #[derive(Default)]
    struct Writes(Vec<String>);

    impl Write for Writes {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.push(String::from_utf8(buf.to_vec()).unwrap());
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_reader_never_sees_part_of_a_line() {
        let mut log = Writes::default();

        super::append(&mut log, "say \"hi\"\nthen stop").unwrap();

        assert_eq!(log.0, vec!["\"say \\\"hi\\\"\\nthen stop\"\n"]);
    }
}
