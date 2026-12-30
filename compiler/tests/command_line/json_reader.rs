//! A strict reader of JSON, enough to read back what the commands write.

#[derive(Clone, Debug, PartialEq)]
pub enum JsonValue {
    Null,
    Boolean(bool),
    Number(usize),
    Text(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    /// The member of an object, which has to be there.
    pub fn get(&self, name: &str) -> &JsonValue {
        self.find(name)
            .unwrap_or_else(|| panic!("no `{name}` in {self:?}"))
    }

    pub fn find(&self, name: &str) -> Option<&JsonValue> {
        let Self::Object(members) = self else {
            panic!("{self:?} is not an object");
        };
        let member = members.iter().find(|(member, _)| member == name);
        member.map(|(_, value)| value)
    }

    pub fn names(&self) -> Vec<&str> {
        let Self::Object(members) = self else {
            panic!("{self:?} is not an object");
        };
        members.iter().map(|(name, _)| name.as_str()).collect()
    }

    pub fn elements(&self) -> &[JsonValue] {
        let Self::Array(elements) = self else {
            panic!("{self:?} is not an array");
        };
        elements
    }

    pub fn text(&self) -> &str {
        let Self::Text(text) = self else {
            panic!("{self:?} is not a text");
        };
        text
    }

    pub fn number(&self) -> usize {
        let Self::Number(number) = self else {
            panic!("{self:?} is not a number");
        };
        *number
    }
}

pub fn read(text: &str) -> JsonValue {
    let mut reader = Reader {
        rest: text.trim_end(),
    };
    let value = reader.value();
    assert_eq!(reader.rest, "", "text behind the value");
    value
}

struct Reader<'text> {
    rest: &'text str,
}

impl Reader<'_> {
    fn accept(&mut self, expected: &str) -> bool {
        match self.rest.strip_prefix(expected) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn expect(&mut self, expected: &str) {
        assert!(self.accept(expected), "no `{expected}` at {}", self.rest);
    }

    fn next(&mut self) -> char {
        let character = self.rest.chars().next().expect("the text ends too early");
        self.rest = &self.rest[character.len_utf8()..];
        character
    }

    fn value(&mut self) -> JsonValue {
        if self.accept("null") {
            JsonValue::Null
        } else if self.accept("true") {
            JsonValue::Boolean(true)
        } else if self.accept("false") {
            JsonValue::Boolean(false)
        } else if self.rest.starts_with('"') {
            JsonValue::Text(self.text())
        } else if self.accept("[") {
            JsonValue::Array(self.list("]", Self::value))
        } else if self.accept("{") {
            JsonValue::Object(self.list("}", |reader| {
                let name = reader.text();
                reader.expect(":");
                (name, reader.value())
            }))
        } else {
            let end = self
                .rest
                .find(|character: char| !character.is_ascii_digit())
                .unwrap_or(self.rest.len());
            let (digits, rest) = self.rest.split_at(end);
            self.rest = rest;
            JsonValue::Number(digits.parse().expect("a number"))
        }
    }

    fn list<Element>(
        &mut self,
        end: &str,
        read_element: impl Fn(&mut Self) -> Element,
    ) -> Vec<Element> {
        let mut elements = Vec::new();
        if self.accept(end) {
            return elements;
        }
        loop {
            elements.push(read_element(self));
            if self.accept(end) {
                return elements;
            }
            self.expect(",");
        }
    }

    fn text(&mut self) -> String {
        self.expect("\"");
        let mut text = String::new();
        loop {
            match self.next() {
                '"' => return text,
                '\\' => {
                    let decoded = match self.next() {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        'u' => {
                            let (digits, rest) = self.rest.split_at(4);
                            self.rest = rest;
                            let code = u32::from_str_radix(digits, 16).expect("four digits");
                            char::from_u32(code).expect("a character")
                        }
                        same @ ('"' | '\\') => same,
                        other => panic!("unknown escape {other}"),
                    };
                    text.push(decoded);
                }
                control if control < ' ' => panic!("a control character in a text"),
                other => text.push(other),
            }
        }
    }
}
