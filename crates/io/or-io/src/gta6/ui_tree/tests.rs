use super::*;

/// A document built record by record; a name is declared by the first record that uses it.
struct Doc {
    bytes: Vec<u8>,
    names: Vec<&'static str>,
    wide: bool,
}

impl Doc {
    fn new(wide: bool) -> Self {
        let mut bytes = b"RBF0".to_vec();
        if wide {
            bytes.extend(WIDE);
        }
        Self {
            bytes,
            names: Vec::new(),
            wide,
        }
    }

    fn record(&mut self, name: &'static str, kind: u8) -> &mut Self {
        let known = self.names.iter().position(|n| *n == name);
        let index = known.unwrap_or(self.names.len());
        self.bytes.extend([index as u8, kind]);
        if known.is_none() {
            self.names.push(name);
            self.bytes.extend((name.len() as u16).to_le_bytes());
            self.bytes.extend(name.as_bytes());
        }
        self
    }

    fn open(&mut self, name: &'static str, attributes: u16) -> &mut Self {
        self.record(name, 0x00);
        self.bytes.extend([0u8; 4]);
        self.bytes.extend(attributes.to_le_bytes());
        self
    }

    fn int(&mut self, name: &'static str, n: u64) -> &mut Self {
        self.record(name, 0x10);
        let width = if self.wide { 8 } else { 4 };
        self.bytes.extend(&n.to_le_bytes()[..width]);
        self
    }

    fn float(&mut self, name: &'static str, x: f32) -> &mut Self {
        self.record(name, 0x40);
        if self.wide {
            self.bytes.extend(f64::from(x).to_le_bytes());
        } else {
            self.bytes.extend(x.to_le_bytes());
        }
        self
    }

    fn flag(&mut self, name: &'static str, set: bool) -> &mut Self {
        self.record(name, if set { 0x20 } else { 0x30 })
    }

    fn string(&mut self, name: &'static str, s: &str) -> &mut Self {
        self.record(name, 0x60);
        self.bytes.extend((s.len() as u16).to_le_bytes());
        self.bytes.extend(s.as_bytes());
        self
    }

    fn text(&mut self, payload: &[u8]) -> &mut Self {
        self.bytes.extend([0xFD, 0xFF]);
        self.bytes.extend((payload.len() as u32).to_le_bytes());
        self.bytes.extend(payload);
        self
    }

    fn close(&mut self) -> &mut Self {
        self.bytes.extend([0xFF, 0xFF]);
        self
    }
}

/// A panel of two items: the first with an attribute, a text and a value after its child.
fn panel(wide: bool) -> Doc {
    let mut doc = Doc::new(wide);
    doc.open("Panel", 0);
    doc.open("Item", 2).string("Id", "first").int("Order", 7);
    doc.open("Label", 0).text(b"Bonjour\0").close();
    doc.float("Width", 1.5).flag("Shown", true).close();
    doc.open("Item", 0).flag("Shown", false).close();
    doc.close();
    doc
}

fn element(name: &str) -> Element {
    Element {
        name: name.into(),
        ..Element::default()
    }
}

#[test]
fn a_document_reads_as_elements_with_attributes_and_ordered_content() {
    for wide in [true, false] {
        let tree = read(&panel(wide).bytes).expect("read");
        assert_eq!(tree.wide, wide);
        let label = Element {
            content: vec![Node::Text(Text::Utf8("Bonjour".into()))],
            ..element("Label")
        };
        let first = Element {
            attributes: vec![
                ("Id".into(), Value::String("first".into())),
                ("Order".into(), Value::Integer(7)),
            ],
            content: vec![
                Node::Element(label),
                Node::Value("Width".into(), Value::Float(1.5)),
                Node::Value("Shown".into(), Value::Bool(true)),
            ],
            ..element("Item")
        };
        let second = Element {
            content: vec![Node::Value("Shown".into(), Value::Bool(false))],
            ..element("Item")
        };
        let want = Element {
            content: vec![Node::Element(first), Node::Element(second)],
            ..element("Panel")
        };
        assert_eq!(tree.root, want);
        let counts = Counts {
            elements: 4,
            attributes: 2,
            values: 3,
            texts: 1,
            depth: 3,
        };
        assert_eq!(tree.counts(), counts);
        let item = tree.root.children().next().expect("an item");
        let label = item.children().next().expect("a label");
        assert_eq!(label.texts().collect::<Vec<_>>(), ["Bonjour"]);
    }
}

#[test]
fn an_element_opens_no_deeper_than_the_bound() {
    let nested = |depth: usize| {
        let mut doc = Doc::new(true);
        for _ in 0..depth {
            doc.open("E", 0);
        }
        for _ in 0..depth {
            doc.close();
        }
        read(&doc.bytes)
    };
    assert_eq!(nested(MAX_DEPTH).expect("read").counts().depth, MAX_DEPTH);
    let refused = nested(MAX_DEPTH + 1);
    assert!(matches!(refused, Err(UiTreeError::Depth { .. })));
}
