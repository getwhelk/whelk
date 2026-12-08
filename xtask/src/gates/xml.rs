pub struct Element {
    pub tag: String,
    attributes: Vec<(String, String)>,
    children: Vec<Node>,
}

enum Node {
    Element(Element),
    Text(String),
}

impl Element {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|child| match child {
            Node::Element(element) => Some(element),
            Node::Text(_) => None,
        })
    }

    pub fn itertext(&self) -> String {
        let mut out = String::new();
        self.collect_text(&mut out);
        out
    }

    fn collect_text(&self, out: &mut String) {
        for child in &self.children {
            match child {
                Node::Text(text) => out.push_str(text),
                Node::Element(element) => element.collect_text(out),
            }
        }
    }
}

pub fn parse(text: &str) -> Result<Element, String> {
    let mut parser = Parser {
        text: &text.replace("\r\n", "\n").replace('\r', "\n"),
        at: 0,
    };
    parser.misc()?;
    if !parser.rest().starts_with('<') {
        return Err(parser.error("the document has no root element"));
    }
    let root = parser.element("")?;
    parser.misc()?;
    if parser.at < parser.text.len() {
        return Err(parser.error("junk after the root element"));
    }
    Ok(root)
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn error(&self, what: &str) -> String {
        let line = self.text[..self.at].matches('\n').count() + 1;
        format!("{what} at line {line}")
    }

    fn skip_space(&mut self) {
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start_matches([' ', '\t', '\n', '\r']).len();
    }

    fn skip_past(&mut self, close: &str, what: &str) -> Result<usize, String> {
        match self.rest().find(close) {
            Some(offset) => {
                let start = self.at;
                self.at += offset + close.len();
                Ok(start + offset)
            }
            None => Err(self.error(&format!("{what} is not closed"))),
        }
    }

    fn misc(&mut self) -> Result<(), String> {
        loop {
            self.skip_space();
            let rest = self.rest();
            if rest.starts_with("<?") {
                self.skip_past("?>", "a processing instruction")?;
            } else if rest.starts_with("<!--") {
                self.skip_past("-->", "a comment")?;
            } else if rest.starts_with("<!DOCTYPE") {
                self.skip_past(">", "the doctype")?;
            } else {
                return Ok(());
            }
        }
    }

    fn name(&mut self) -> Result<String, String> {
        let rest = self.rest();
        let length = rest
            .find(|char: char| {
                char.is_whitespace() || matches!(char, '/' | '>' | '=' | '<' | '"' | '\'')
            })
            .unwrap_or(rest.len());
        if length == 0 {
            return Err(self.error("a name is missing"));
        }
        self.at += length;
        Ok(rest[..length].to_string())
    }

    fn element(&mut self, namespace: &str) -> Result<Element, String> {
        self.at += 1;
        let raw = self.name()?;
        let mut attributes = Vec::new();
        loop {
            self.skip_space();
            let rest = self.rest();
            if rest.starts_with("/>") || rest.starts_with('>') {
                break;
            }
            if rest.is_empty() {
                return Err(self.error("a start tag is not closed"));
            }
            let key = self.name()?;
            self.skip_space();
            if !self.rest().starts_with('=') {
                return Err(self.error("an attribute has no value"));
            }
            self.at += 1;
            self.skip_space();
            let quote = match self.rest().chars().next() {
                Some(quote @ ('"' | '\'')) => quote,
                _ => return Err(self.error("an attribute value is not quoted")),
            };
            self.at += 1;
            let start = self.at;
            let end = self.skip_past(&quote.to_string(), "an attribute value")?;
            let value = decode(&self.text[start..end].replace(['\t', '\n'], " "))
                .map_err(|what| self.error(&what))?;
            if attributes.iter().any(|(seen, _)| *seen == key) {
                return Err(self.error("an attribute is repeated"));
            }
            attributes.push((key, value));
        }
        let namespace = attributes
            .iter()
            .find(|(key, _)| key == "xmlns")
            .map_or(namespace.to_string(), |(_, value)| value.clone());
        let tag = if raw.contains(':') || namespace.is_empty() {
            raw.clone()
        } else {
            format!("{{{namespace}}}{raw}")
        };
        let mut element = Element {
            tag,
            attributes,
            children: Vec::new(),
        };
        if self.rest().starts_with("/>") {
            self.at += 2;
            return Ok(element);
        }
        self.at += 1;
        loop {
            let rest = self.rest();
            if rest.starts_with("</") {
                self.at += 2;
                let closing = self.name()?;
                self.skip_space();
                if closing != raw || !self.rest().starts_with('>') {
                    return Err(self.error("a closing tag does not match"));
                }
                self.at += 1;
                return Ok(element);
            }
            if rest.starts_with("<!--") {
                self.skip_past("-->", "a comment")?;
            } else if rest.starts_with("<![CDATA[") {
                self.at += "<![CDATA[".len();
                let start = self.at;
                let end = self.skip_past("]]>", "a CDATA section")?;
                let text = self.text[start..end].to_string();
                element.children.push(Node::Text(text));
            } else if rest.starts_with("<?") {
                self.skip_past("?>", "a processing instruction")?;
            } else if rest.starts_with('<') {
                let child = self.element(&namespace)?;
                element.children.push(Node::Element(child));
            } else if rest.is_empty() {
                return Err(self.error("an element is not closed"));
            } else {
                let length = rest.find('<').unwrap_or(rest.len());
                let text = decode(&rest[..length]).map_err(|what| self.error(&what))?;
                self.at += length;
                element.children.push(Node::Text(text));
            }
        }
    }
}

fn decode(text: &str) -> Result<String, String> {
    if !text.contains('&') {
        return Ok(text.to_string());
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semicolon) = after.find(';') else {
            return Err("an entity is not closed".to_string());
        };
        let name = &after[..semicolon];
        let decoded = match name {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let number = if let Some(hex) = name.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16).ok()
                } else if let Some(decimal) = name.strip_prefix('#') {
                    decimal.parse().ok()
                } else {
                    return Err(format!("the entity &{name}; is undefined"));
                };
                number
                    .and_then(char::from_u32)
                    .ok_or_else(|| format!("the reference &{name}; is not a character"))?
            }
        };
        out.push(decoded);
        rest = &after[semicolon + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn strings_plurals_attributes_and_text_are_read() {
        let root = parse(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!-- top -->\n<resources xmlns:tools=\"t\">\n\
             <string name=\"a\" tools:ignore=\"x\">Hi &amp; <b>bold</b> %1$s<!-- c --> \\'q\\'</string>\n\
             <string name='b' translatable=\"false\"><![CDATA[<raw>]]></string>\n\
             <plurals name=\"p\"><item quantity=\"one\">&#49; &#x41;</item></plurals>\n<x/>\n</resources>\n",
        )
        .expect("the document parses");
        assert_eq!(root.tag, "resources");
        let children: Vec<&Element> = root.elements().collect();
        assert_eq!(children.len(), 4);
        assert_eq!(children[0].get("name"), Some("a"));
        assert_eq!(children[0].get("ignore"), None);
        assert_eq!(children[0].itertext(), "Hi & bold %1$s \\'q\\'");
        assert_eq!(children[1].get("translatable"), Some("false"));
        assert_eq!(children[1].itertext(), "<raw>");
        let item = children[2].elements().next().expect("an item");
        assert_eq!(item.get("quantity"), Some("one"));
        assert_eq!(item.itertext(), "1 A");
        assert_eq!(children[3].tag, "x");
    }

    #[test]
    fn a_default_namespace_changes_the_tag() {
        let root = parse("<resources xmlns=\"u\"><string name=\"a\">x</string></resources>")
            .expect("the document parses");
        assert_eq!(root.tag, "{u}resources");
        assert_eq!(root.elements().next().expect("a child").tag, "{u}string");
    }

    #[test]
    fn a_broken_document_is_an_error() {
        assert!(parse("<resources><string name=\"a\">x</resources>").is_err());
        assert!(parse("<resources><string name=\"a\">&nbsp;</string></resources>").is_err());
        assert!(parse("<resources>").is_err());
        assert!(parse("<a/><b/>").is_err());
    }

    #[test]
    fn every_real_strings_file_parses() {
        let root = crate::tree::repo_root().join("android");
        let mut read = 0;
        for module in std::fs::read_dir(&root).expect("android/ exists").flatten() {
            let res = module.path().join("src/main/res");
            for values in std::fs::read_dir(&res).into_iter().flatten().flatten() {
                let path = values.path().join("strings.xml");
                if let Ok(text) = std::fs::read_to_string(&path) {
                    let parsed =
                        parse(&text).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
                    assert_eq!(parsed.tag, "resources");
                    assert!(parsed.elements().count() > 0);
                    read += 1;
                }
            }
        }
        assert!(read >= 16, "read {read} strings files");
    }
}
