//! Minimal parser for Valve's text KeyValues format (`libraryfolders.vdf`, `appmanifest_*.acf`).

#[derive(Debug, Clone, PartialEq)]
pub enum Vdf {
    Str(String),
    Obj(Vec<(String, Vdf)>),
}

impl Vdf {
    pub fn get(&self, key: &str) -> Option<&Vdf> {
        match self {
            Vdf::Obj(items) => items.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v),
            Vdf::Str(_) => None,
        }
    }
    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Vdf::Str(s) => Some(s),
            Vdf::Obj(_) => None,
        }
    }
    pub fn entries(&self) -> &[(String, Vdf)] {
        match self {
            Vdf::Obj(items) => items,
            Vdf::Str(_) => &[],
        }
    }
}

/// Parses a document; the result is an object containing the root key(s).
pub fn parse(input: &str) -> Option<Vdf> {
    let mut tokens = Tokenizer { chars: input.chars().peekable() };
    let items = parse_obj(&mut tokens, true)?;
    Some(Vdf::Obj(items))
}

enum Token {
    Str(String),
    Open,
    Close,
}

struct Tokenizer<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
}

impl Tokenizer<'_> {
    fn next_token(&mut self) -> Option<Token> {
        loop {
            let c = *self.chars.peek()?;
            if c.is_whitespace() {
                self.chars.next();
            } else if c == '/' {
                self.chars.next();
                if self.chars.peek() == Some(&'/') {
                    for c in self.chars.by_ref() {
                        if c == '\n' {
                            break;
                        }
                    }
                }
            } else {
                break;
            }
        }
        match self.chars.next()? {
            '{' => Some(Token::Open),
            '}' => Some(Token::Close),
            '"' => {
                let mut s = String::new();
                while let Some(c) = self.chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match self.chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(other) => s.push(other),
                            None => break,
                        },
                        c => s.push(c),
                    }
                }
                Some(Token::Str(s))
            }
            first => {
                let mut s = String::from(first);
                while let Some(&c) = self.chars.peek() {
                    if c.is_whitespace() || c == '{' || c == '}' || c == '"' {
                        break;
                    }
                    s.push(c);
                    self.chars.next();
                }
                Some(Token::Str(s))
            }
        }
    }
}

fn parse_obj(t: &mut Tokenizer, top: bool) -> Option<Vec<(String, Vdf)>> {
    let mut items = Vec::new();
    loop {
        let key = match t.next_token() {
            Some(Token::Str(s)) => s,
            Some(Token::Close) => return Some(items),
            Some(Token::Open) => return None,
            None => return if top { Some(items) } else { None },
        };
        match t.next_token()? {
            Token::Str(v) => items.push((key, Vdf::Str(v))),
            Token::Open => items.push((key, Vdf::Obj(parse_obj(t, false)?))),
            Token::Close => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_library_folders() {
        let doc = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"/home/deck/.local/share/Steam"
		"apps"
		{
			"228980"		"123"
		}
	}
	// comment
	"1" { "path" "/run/media/mmcblk0p1" }
}
"#;
        let v = parse(doc).unwrap();
        let lf = v.get("libraryfolders").unwrap();
        assert_eq!(lf.entries().len(), 2);
        assert_eq!(lf.get("0").unwrap().str("path"), Some("/home/deck/.local/share/Steam"));
        assert_eq!(lf.get("1").unwrap().str("path"), Some("/run/media/mmcblk0p1"));
    }

    #[test]
    fn escapes() {
        let v = parse(r#""a" { "path" "C:\\Program Files (x86)\\Steam" }"#).unwrap();
        assert_eq!(v.get("a").unwrap().str("path"), Some(r"C:\Program Files (x86)\Steam"));
    }
}
