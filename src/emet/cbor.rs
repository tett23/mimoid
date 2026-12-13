use super::ast::AstError;
use crate::json::{JSON_MAX_DEPTH, JsonValue};
use std::collections::BTreeSet;
use std::io::{self, BufRead};

const BREAK: u8 = 0xff;
const INDEFINITE: u8 = 31;

pub(super) fn decode(input: impl BufRead) -> Result<JsonValue, AstError> {
    let mut decoder = Decoder { input, offset: 0 };
    let first = decoder.byte()?;
    let value = decoder.value(first, 0)?;
    let end = decoder.offset;
    if decoder.read(&mut [0])? != 0 {
        return Err(error(end, "trailing bytes after CBOR item"));
    }
    Ok(value)
}

struct Decoder<R> {
    input: R,
    offset: u64,
}

fn error(offset: u64, message: impl std::fmt::Display) -> AstError {
    AstError::new(format!("CBOR parse error at byte {offset}: {message}"))
}

impl<R: BufRead> Decoder<R> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, AstError> {
        loop {
            match self.input.read(buf) {
                Ok(n) => {
                    self.offset += n as u64;
                    return Ok(n);
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(error(self.offset, err)),
            }
        }
    }

    fn read_exact(&mut self, mut buf: &mut [u8]) -> Result<(), AstError> {
        while !buf.is_empty() {
            let n = self.read(buf)?;
            if n == 0 {
                return Err(error(self.offset, "unexpected EOF"));
            }
            buf = &mut buf[n..];
        }
        Ok(())
    }

    fn byte(&mut self) -> Result<u8, AstError> {
        let mut bytes = [0];
        self.read_exact(&mut bytes)?;
        Ok(bytes[0])
    }

    fn argument(&mut self, additional: u8) -> Result<u64, AstError> {
        match additional {
            0..=23 => Ok(u64::from(additional)),
            24..=27 => {
                let width = 1 << (additional - 24);
                let mut bytes = [0; 8];
                self.read_exact(&mut bytes[8 - width..])?;
                Ok(u64::from_be_bytes(bytes))
            }
            _ => Err(error(self.offset - 1, "invalid CBOR argument")),
        }
    }

    fn length(&mut self, additional: u8) -> Result<Option<u64>, AstError> {
        if additional == INDEFINITE {
            Ok(None)
        } else {
            self.argument(additional).map(Some)
        }
    }

    fn value(&mut self, head: u8, depth: usize) -> Result<JsonValue, AstError> {
        let additional = head & 31;
        match head >> 5 {
            0 => Ok(JsonValue::Num(self.argument(additional)?.to_string())),
            1 => {
                let magnitude = i128::from(self.argument(additional)?);
                Ok(JsonValue::Num((-1 - magnitude).to_string()))
            }
            3 => self.text(additional).map(JsonValue::Str),
            4 | 5 if depth == JSON_MAX_DEPTH => Err(error(
                self.offset - 1,
                format_args!("CBOR nesting depth exceeds maximum {JSON_MAX_DEPTH}"),
            )),
            4 => self.array(additional, depth + 1).map(JsonValue::Array),
            5 => self.map(additional, depth + 1).map(JsonValue::Object),
            7 if head == 0xf4 => Ok(JsonValue::Bool(false)),
            7 if head == 0xf5 => Ok(JsonValue::Bool(true)),
            7 if head == 0xf6 => Ok(JsonValue::Null),
            _ => Err(error(
                self.offset - 1,
                format_args!("unsupported CBOR item (0x{head:02x})"),
            )),
        }
    }

    fn text(&mut self, additional: u8) -> Result<String, AstError> {
        if let Some(length) = self.length(additional)? {
            return self.text_chunk(length);
        }
        let mut text = String::new();
        loop {
            let head = self.byte()?;
            if head == BREAK {
                return Ok(text);
            }
            let additional = head & 31;
            if head >> 5 != 3 || additional == INDEFINITE {
                return Err(error(self.offset - 1, "expected definite CBOR text chunk"));
            }
            let length = self.argument(additional)?;
            text.push_str(&self.text_chunk(length)?);
        }
    }

    fn text_chunk(&mut self, mut length: u64) -> Result<String, AstError> {
        let start = self.offset;
        let mut bytes = Vec::new();
        while length != 0 {
            let chunk = match self.input.fill_buf() {
                Ok([]) => {
                    return Err(error(self.offset, "unexpected EOF"));
                }
                Ok(chunk) => chunk,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(error(self.offset, err)),
            };
            let n = length.min(chunk.len() as u64) as usize;
            // Only reserve storage for bytes that have successfully arrived.
            bytes.extend_from_slice(&chunk[..n]);
            self.input.consume(n);
            self.offset += n as u64;
            length -= n as u64;
        }
        String::from_utf8(bytes).map_err(|err| {
            error(
                start + err.utf8_error().valid_up_to() as u64,
                "invalid UTF-8 in CBOR text",
            )
        })
    }

    fn next_item(&mut self, remaining: &mut Option<u64>) -> Result<Option<u8>, AstError> {
        match remaining {
            Some(0) => Ok(None),
            Some(n) => {
                *n -= 1;
                self.byte().map(Some)
            }
            None => {
                let head = self.byte()?;
                Ok((head != BREAK).then_some(head))
            }
        }
    }

    fn array(&mut self, additional: u8, depth: usize) -> Result<Vec<JsonValue>, AstError> {
        let mut remaining = self.length(additional)?;
        let mut items = Vec::new();
        while let Some(head) = self.next_item(&mut remaining)? {
            items.push(self.value(head, depth)?);
        }
        Ok(items)
    }

    fn map(&mut self, additional: u8, depth: usize) -> Result<Vec<(String, JsonValue)>, AstError> {
        let mut remaining = self.length(additional)?;
        let mut fields = Vec::new();
        let mut keys = BTreeSet::new();
        while let Some(key_head) = self.next_item(&mut remaining)? {
            let key_offset = self.offset - 1;
            if key_head >> 5 != 3 {
                return Err(error(key_offset, "expected a CBOR text map key"));
            }
            let key = self.text(key_head & 31)?;
            if !keys.insert(key.clone()) {
                return Err(error(
                    key_offset,
                    format_args!("duplicate CBOR map key {key:?}"),
                ));
            }
            let value_head = self.byte()?;
            let value = self.value(value_head, depth)?;
            fields.push((key, value));
        }
        Ok(fields)
    }
}
