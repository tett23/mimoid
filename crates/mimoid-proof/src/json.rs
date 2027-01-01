//! The part of JSON that Lean writes: no number with a fraction.

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Num(i64),
    Str(String),
    List(Vec<Json>),
    /// In the order of the text.
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub(crate) fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub(crate) fn str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn num(&self) -> Option<i64> {
        match self {
            Self::Num(n) => Some(*n),
            _ => None,
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        let mut p = Parser { text, at: 0 };
        let value = p.value(0)?;
        p.space();
        (p.at == text.len()).then_some(value)
    }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn space(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
            self.at += 1;
        }
    }

    fn take(&mut self, token: &str) -> Option<()> {
        self.space();
        self.text[self.at..].starts_with(token).then(|| {
            self.at += token.len();
        })
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > 64 {
            return None;
        }
        self.space();
        match self.peek()? {
            b'"' => self.string().map(Json::Str),
            b'{' => {
                let mut fields = Vec::new();
                self.list("{", "}", |p| {
                    p.space();
                    let key = p.string()?;
                    p.take(":")?;
                    fields.push((key, p.value(depth + 1)?));
                    Some(())
                })?;
                Some(Json::Obj(fields))
            }
            b'[' => {
                let mut items = Vec::new();
                self.list("[", "]", |p| {
                    items.push(p.value(depth + 1)?);
                    Some(())
                })?;
                Some(Json::List(items))
            }
            b't' => self.take("true").map(|()| Json::Bool(true)),
            b'f' => self.take("false").map(|()| Json::Bool(false)),
            b'n' => self.take("null").map(|()| Json::Null),
            _ => {
                let from = self.at;
                while self.peek().is_some_and(|b| b == b'-' || b.is_ascii_digit()) {
                    self.at += 1;
                }
                self.text[from..self.at].parse().ok().map(Json::Num)
            }
        }
    }

    fn list(
        &mut self,
        open: &str,
        close: &str,
        mut item: impl FnMut(&mut Self) -> Option<()>,
    ) -> Option<()> {
        self.take(open)?;
        if self.take(close).is_some() {
            return Some(());
        }
        loop {
            item(self)?;
            if self.take(",").is_none() {
                return self.take(close);
            }
        }
    }

    fn hex4(&mut self) -> Option<u32> {
        let digits = self.text.get(self.at..self.at + 4)?;
        self.at += 4;
        u32::from_str_radix(digits, 16).ok()
    }

    fn string(&mut self) -> Option<String> {
        self.take("\"")?;
        let mut out = String::new();
        loop {
            let c = self.text[self.at..].chars().next()?;
            self.at += c.len_utf8();
            match c {
                '"' => return Some(out),
                '\\' => {
                    let e = self.peek()?;
                    self.at += 1;
                    out.push(match e {
                        b'"' | b'\\' | b'/' => char::from(e),
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let mut code = self.hex4()?;
                            if (0xd800..0xdc00).contains(&code) {
                                self.text[self.at..].starts_with("\\u").then_some(())?;
                                self.at += 2;
                                let low = self.hex4()?.checked_sub(0xdc00).filter(|l| *l < 1024)?;
                                code = 0x10000 + ((code - 0xd800) << 10) + low;
                            }
                            char::from_u32(code)?
                        }
                        _ => return None,
                    });
                }
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0471_i1_json_of_lean_is_read() {
        let v = Json::parse(
            r#"{"a":[1,-2, true,null],"b":{"s":"x\n\"\u00e9\ud83d\ude00é"},"e":[],"o":{}}"#,
        )
        .unwrap();
        assert_eq!(
            v.get("a").unwrap(),
            &Json::List(vec![
                Json::Num(1),
                Json::Num(-2),
                Json::Bool(true),
                Json::Null
            ])
        );
        assert_eq!(
            v.get("b").unwrap().get("s").unwrap().str(),
            Some("x\n\"é\u{1f600}é")
        );
        assert_eq!(v.get("e"), Some(&Json::List(vec![])));
        for bad in [
            "",
            "{",
            "[1",
            "[1,]",
            "{\"a\"}",
            "1 2",
            "\"\\x\"",
            "1.5",
            "\"\\ud800\"",
            "é",
        ] {
            assert_eq!(Json::parse(bad), None, "{bad}");
        }
        assert_eq!(Json::parse(&"[".repeat(100_000)), None);
    }
}
