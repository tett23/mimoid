//! The values that TLC writes, in a graph of states or an error.

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Value {
    Int(i64),
    Bool(bool),
    Str(String),
    /// A sequence or a function on 1 .. n.
    Seq(Vec<Value>),
    Set(Vec<Value>),
    Record(Vec<(String, Value)>),
}

impl Value {
    /// Reads the whole `text`, without the backslashes of a label in a graph.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut p = Parser { rest: text };
        let value = p.value()?;
        p.skip();
        if p.rest.is_empty() {
            return Ok(value);
        }
        Err(format!("unexpected `{}` in the value `{text}`", p.rest))
    }

    pub fn int(&self) -> i64 {
        match self {
            Self::Int(i) => *i,
            _ => panic!("not a number: {self:?}"),
        }
    }

    pub fn is_true(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            _ => panic!("not a truth value: {self:?}"),
        }
    }

    pub fn str(&self) -> &str {
        match self {
            Self::Str(s) => s,
            _ => panic!("not a string: {self:?}"),
        }
    }

    pub fn items(&self) -> &[Self] {
        match self {
            Self::Seq(v) | Self::Set(v) => v,
            _ => panic!("not a sequence or a set: {self:?}"),
        }
    }

    pub fn field(&self, name: &str) -> &Self {
        match self {
            Self::Record(v) => v.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
        .unwrap_or_else(|| panic!("no field {name}: {self:?}"))
    }
}

struct Parser<'a> {
    rest: &'a str,
}

impl Parser<'_> {
    fn skip(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip();
        match self.rest.strip_prefix(token) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn word(&mut self, accepts: impl Fn(char) -> bool) -> String {
        let end = self.rest.find(|c| !accepts(c)).unwrap_or(self.rest.len());
        let (word, rest) = self.rest.split_at(end);
        self.rest = rest;
        word.to_owned()
    }

    fn list(&mut self, end: &str) -> Result<Vec<Value>, String> {
        let mut items = Vec::new();
        while !self.eat(end) {
            if !items.is_empty() && !self.eat(",") {
                return Err(format!("expected `,` or `{end}` at `{}`", self.rest));
            }
            items.push(self.value()?);
        }
        Ok(items)
    }

    fn value(&mut self) -> Result<Value, String> {
        if self.eat("<<") {
            return Ok(Value::Seq(self.list(">>")?));
        }
        if self.eat("{") {
            return Ok(Value::Set(self.list("}")?));
        }
        if self.eat("[") {
            let mut fields = Vec::new();
            while !self.eat("]") {
                if !fields.is_empty() && !self.eat(",") {
                    return Err(format!("expected `,` or `]` at `{}`", self.rest));
                }
                self.skip();
                let name = self.word(|c| c.is_alphanumeric() || c == '_');
                if !self.eat("|->") {
                    return Err(format!("expected `|->` at `{}`", self.rest));
                }
                fields.push((name, self.value()?));
            }
            return Ok(Value::Record(fields));
        }
        if self.eat("\"") {
            let text = self.word(|c| c != '"');
            return match self.eat("\"") {
                true => Ok(Value::Str(text)),
                false => Err("a string does not end".to_owned()),
            };
        }
        let word = self.word(|c| c.is_alphanumeric() || c == '-');
        match word.as_str() {
            "TRUE" => Ok(Value::Bool(true)),
            "FALSE" => Ok(Value::Bool(false)),
            _ => (word.parse().map(Value::Int))
                .map_err(|_| format!("no value at `{word}{}`", self.rest)),
        }
    }
}
