//! Read a synthetic runtime log tail without emitting text or paths.
use redmi_wire_core::local_file::{is_explicit_local_path, with_regular_tail};
use std::{
    ffi::OsString,
    io::{self, Read},
    path::Path,
    process::ExitCode,
};

pub const USAGE: &str = "redmi-wire-core log-summary --file PATH";
const FAILURE: &str = "Could not summarize the selected local runtime log.";
const TAIL_LIMIT: usize = 2 * 1024 * 1024;
const PREFIX_LEN: usize = 35;

#[derive(Default)]
struct Counts {
    levels: [usize; 3], // ERROR, INFO, WARN (the output is sorted).
    legacy: usize,
    unclassified: usize,
    partial: bool,
    tail_only: bool,
}

impl Counts {
    fn json(&self) -> String {
        let [error, info, warn] = self.levels;
        format!(
            concat!(
                r#"{{"legacy_lines": {legacy}, "levels": {{"ERROR": {error}, "INFO": {info}, "WARN": {warn}}}, "#,
                r#""partial_tail_omitted": {partial}, "tail_only": {tail_only}, "unclassified_lines": {unclassified}}}"#
            ),
            legacy = self.legacy,
            error = error,
            info = info,
            warn = warn,
            partial = self.partial,
            tail_only = self.tail_only,
            unclassified = self.unclassified,
        )
    }
}

fn matches_digits_pattern(data: &[u8], pattern: &[u8]) -> bool {
    data.len() == pattern.len()
        && data.iter().zip(pattern).all(|(&byte, &expected)| {
            if expected == b'#' {
                byte.is_ascii_digit()
            } else {
                byte == expected
            }
        })
}

/// Equivalent to the byte-regex header. No date validation, UTF-8 decoding,
/// or text matching beyond the fixed ASCII prefix.
fn header(prefix: &[u8; PREFIX_LEN]) -> Option<(usize, usize)> {
    if !matches_digits_pattern(&prefix[..27], b"[####-##-## ##:##:##.###] [") {
        return None;
    }
    match &prefix[27..] {
        b"ERROR] [" => Some((0, 35)),
        [b'I', b'N', b'F', b'O', b']', b' ', b'[', _] => Some((1, 34)),
        [b'W', b'A', b'R', b'N', b']', b' ', b'[', _] => Some((2, 34)),
        _ => None,
    }
}

struct Line {
    prefix: [u8; PREFIX_LEN],
    seen: usize,
    level: Option<usize>,
    close: bool,
    delimiter: bool,
}

impl Line {
    fn new() -> Self {
        Self { prefix: [0; PREFIX_LEN], seen: 0, level: None, close: false, delimiter: false }
    }

    fn byte(&mut self, byte: u8) {
        if self.seen < PREFIX_LEN {
            self.prefix[self.seen] = byte;
            self.seen += 1;
            if self.seen == PREFIX_LEN {
                if let Some((level, first_tag_byte)) = header(&self.prefix) {
                    self.level = Some(level);
                    self.close = self.prefix.get(first_tag_byte) == Some(&b']');
                }
            }
        } else if self.level.is_some() && !self.delimiter {
            self.delimiter = self.close && byte == b' ';
            self.close = byte == b']';
        }
    }

    fn finish(&self, counts: &mut Counts) {
        if let Some(level) = self.level.filter(|_| self.delimiter) {
            counts.levels[level] += 1;
        } else if self.seen >= 11 && matches_digits_pattern(&self.prefix[..11], b"[##:##:##] ") {
            counts.legacy += 1;
        } else {
            counts.unclassified += 1;
        }
    }
}

fn summarize(tail_only: bool, input: &mut dyn Read) -> io::Result<Counts> {
    let mut bytes = [0; 8 * 1024];
    let mut discard = tail_only;
    let mut counts = Counts { tail_only, ..Counts::default() };
    let mut line = Line::new();
    loop {
        let read = match input.read(&mut bytes) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if read == 0 {
            break;
        }
        for &byte in &bytes[..read] {
            if byte == b'\n' {
                if !discard {
                    line.finish(&mut counts);
                }
                discard = false;
                counts.partial = false;
                line = Line::new();
            } else {
                counts.partial = true;
                if !discard {
                    line.byte(byte);
                }
            }
        }
    }
    Ok(counts)
}

fn error() -> ExitCode {
    eprintln!("{FAILURE}");
    ExitCode::from(2)
}

pub fn run(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    let mut file = None;
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            println!("{USAGE}\nAggregate counts from an explicit runtime.log or runtime.1.log.");
            return ExitCode::SUCCESS;
        }
        if arg == "--file" {
            file = args.next().filter(|value| {
                value == "-" || !value.as_encoded_bytes().starts_with(b"-")
            });
            if file.is_none() {
                return error();
            }
        } else if let Some(value) = arg.as_encoded_bytes().strip_prefix(b"--file=") {
            // The ASCII prefix ends at a native encoded-byte boundary.
            file = Some(unsafe { OsString::from_encoded_bytes_unchecked(value.to_vec()) });
        } else {
            return error();
        }
        // Check each occurrence; the last valid flag selects the only read.
        if !file.as_ref().is_some_and(|p| is_explicit_local_path(p)) {
            return error();
        }
    }
    let Some(file) = file else {
        return error();
    };
    let path = Path::new(&file);
    if !path.file_name().is_some_and(|name| name == "runtime.log" || name == "runtime.1.log") {
        return error();
    }
    match with_regular_tail(path, TAIL_LIMIT, summarize) {
        Ok(counts) => {
            println!("{}", counts.json());
            ExitCode::SUCCESS
        }
        Err(_) => error(),
    }
}
