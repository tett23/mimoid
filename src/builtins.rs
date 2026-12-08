use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ValType {
    Scalar,
    HeapPtr,
    SmallInt,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct CtorInfo {
    pub tag: u32,
    pub arity: usize,
    pub field_names: Vec<String>,
    pub field_types: Vec<ValType>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinKind {
    Div,
    Stub,
}

#[derive(Debug, Clone)]
pub struct BuiltinFnInfo {
    pub arity: usize,
    pub kind: BuiltinKind,
}

fn insert_ctor(
    m: &mut BTreeMap<String, CtorInfo>,
    qualified: Option<&str>,
    name: &str,
    tag: u32,
    fields: &[&str],
    types: &[ValType],
) {
    debug_assert_eq!(fields.len(), types.len());
    let info = CtorInfo {
        tag,
        arity: fields.len(),
        field_names: fields.iter().map(|s| (*s).to_owned()).collect(),
        field_types: types.to_vec(),
    };
    if let Some(q) = qualified {
        m.insert(format!("{q}.{name}"), info.clone());
    }
    m.entry(name.to_owned()).or_insert(info);
}

pub fn default_ctors() -> BTreeMap<String, CtorInfo> {
    let mut m = BTreeMap::new();

    let reg_plain = |m: &mut BTreeMap<String, CtorInfo>,
                     qualified: Option<&str>,
                     name: &str,
                     tag: u32,
                     fields: &[&str]| {
        let types = vec![ValType::Unknown; fields.len()];
        insert_ctor(m, qualified, name, tag, fields, &types);
    };

    // Core primitives
    reg_plain(&mut m, None, "False", 0, &[]);
    reg_plain(&mut m, None, "True", 1, &[]);
    reg_plain(&mut m, None, "Unit", 0, &[]);
    reg_plain(&mut m, None, "Nil", 0, &[]);
    insert_ctor(
        &mut m,
        None,
        "Cons",
        1,
        &["head", "tail"],
        &[ValType::Unknown, ValType::HeapPtr],
    );
    reg_plain(&mut m, None, "Nothing", 0, &[]);
    insert_ctor(&mut m, None, "Just", 1, &["value"], &[ValType::Unknown]);
    insert_ctor(&mut m, None, "Left", 0, &["left"], &[ValType::Unknown]);
    insert_ctor(&mut m, None, "Right", 1, &["right"], &[ValType::Unknown]);

    let mut reg = |qualified: Option<&str>, name: &str, tag: u32, fields: &[&str]| {
        reg_plain(&mut m, qualified, name, tag, fields);
    };

    // Inline (Golem.Emet.Builtins.inlineSource)
    let inline_ctors: &[(&str, &[&str])] = &[
        ("Text", &["f0"]),
        ("Ruby", &["f0"]),
        ("Kenten", &["f0", "f1"]),
        ("Color", &["f0", "f1"]),
        ("CharStyle", &["f0", "f1"]),
        ("Tcy", &["f0"]),
        ("Warichu", &["f0"]),
        ("Upright", &["f0"]),
        ("Number", &["f0", "f1"]),
        ("Ref", &["f0", "f1"]),
        ("Deferred", &["f0"]),
        ("Note", &["f0"]),
        ("Sidenote", &["f0"]),
        ("Endnote", &["f0"]),
        ("IndexMark", &["f0", "f1", "f2"]),
        ("Cite", &["f0"]),
        ("ProofComment", &["f0"]),
        ("LineBreak", &[]),
        ("Aki", &["f0"]),
        ("Kern", &["f0"]),
        ("VariationGlyph", &["f0", "f1"]),
        ("DirectCid", &["f0", "f1", "f2", "f3"]),
        ("OpenTypeFeatures", &["f0", "f1"]),
        ("FontAxes", &["f0", "f1", "f2"]),
        ("ChannelItem", &["f0", "f1", "f2", "f3"]),
        ("Link", &["f0", "f1"]),
        ("Lang", &["f0", "f1"]),
        ("Fill", &[]),
        ("HideInline", &["f0"]),
        ("Distribute", &["f0", "f1"]),
        ("FontFallback", &["f0", "f1"]),
        ("Outlined", &["f0"]),
        ("Unit", &["f0", "f1", "f2", "f3", "f4"]),
    ];
    for (idx, (name, fields)) in inline_ctors.iter().enumerate() {
        reg(Some("Inline"), name, idx as u32, fields);
    }

    reg(Some("Inline"), "UnitIdeograph", 0, &[]);
    reg(Some("Inline"), "UnitWestern", 1, &[]);
    reg(Some("Inline"), "UnitSideways", 0, &[]);
    reg(Some("Inline"), "UnitUpright", 1, &[]);
    reg(Some("Inline"), "FontFallbackRole", 0, &["f0", "f1"]);
    reg(Some("Inline"), "RubyAnnotation", 0, &["f0", "f1", "f2"]);
    reg(Some("Inline"), "CiteItem", 0, &["f0", "f1", "f2", "f3"]);
    reg(Some("Inline"), "CiteYearItem", 1, &["f0", "f1", "f2", "f3"]);
    reg(Some("Inline"), "Locator", 0, &["f0", "f1"]);
    reg(Some("Inline"), "LocNumber", 0, &["f0"]);
    reg(Some("Inline"), "LocRange", 1, &["f0", "f1"]);
    reg(Some("Inline"), "LocText", 2, &["f0"]);
    reg(Some("Inline"), "IndexPoint", 0, &[]);
    reg(Some("Inline"), "IndexRangeBegin", 1, &[]);
    reg(Some("Inline"), "IndexRangeEnd", 2, &[]);
    reg(Some("Inline"), "IndexSee", 3, &["f0", "f1"]);
    reg(Some("Inline"), "SeeAuto", 0, &[]);
    reg(Some("Inline"), "SeeOnly", 1, &[]);
    reg(Some("Inline"), "SeeAlso", 2, &[]);
    reg(Some("Inline"), "TcyLiteral", 0, &["f0"]);
    reg(Some("Inline"), "TcyNumber", 1, &["f0"]);
    reg(Some("Inline"), "Kanji", 0, &[]);
    reg(Some("Inline"), "KanjiDigits", 1, &[]);
    reg(Some("Inline"), "TateChuYoko", 2, &[]);
    for (idx, name) in [
        "Sesame",
        "OpenSesame",
        "Dot",
        "OpenDot",
        "Circle",
        "OpenCircle",
        "DoubleCircle",
        "OpenDoubleCircle",
        "Triangle",
        "OpenTriangle",
    ]
    .iter()
    .enumerate()
    {
        reg(Some("Inline"), name, idx as u32, &[]);
    }
    reg(Some("Inline"), "RefNumber", 0, &[]);
    reg(Some("Inline"), "RefTitle", 1, &[]);
    reg(Some("Inline"), "RefPage", 2, &[]);
    reg(Some("Inline"), "Zw", 0, &["f0"]);
    reg(Some("Inline"), "Sp", 1, &["f0"]);
    reg(Some("Inline"), "FontAxis", 0, &["f0", "f1"]);
    reg(Some("Inline"), "Opaque", 0, &["f0"]);
    reg(Some("Inline"), "SpanOpaque", 0, &[]);
    reg(Some("Inline"), "Word", 0, &["f0"]);
    reg(Some("Inline"), "Keyword", 1, &["f0", "f1"]);

    // Block (Golem.Emet.Builtins.blockSource)
    let block_ctors: &[(&str, &[&str])] = &[
        ("Paragraph", &["f0", "f1"]),
        ("KeyedParagraph", &["f0", "f1", "f2"]),
        ("Heading", &["f0", "f1", "f2"]),
        ("BulletList", &["f0"]),
        ("OrderedList", &["f0"]),
        ("DefList", &["f0"]),
        ("TableBlock", &["f0"]),
        ("KeyedTableBlock", &["f0", "f1"]),
        ("CodeBlock", &["f0"]),
        ("FigureBlock", &["f0"]),
        ("ChannelOutput", &["f0"]),
        ("ForcedBreak", &["f0"]),
        ("PageControl", &["f0"]),
        ("BlankLines", &["f0"]),
        ("Separator", &["f0"]),
        ("FrameBlock", &["f0", "f1"]),
        ("PathBlock", &["f0"]),
        ("MasterBlock", &["f0"]),
        ("HideBlock", &["f0", "f1"]),
        ("HidePage", &["f0", "f1", "f2", "f3", "f4"]),
        ("TextArtBlock", &["f0", "f1", "f2", "f3"]),
    ];
    for (idx, (name, fields)) in block_ctors.iter().enumerate() {
        reg(Some("Block"), name, idx as u32, fields);
    }

    reg(Some("Block"), "PathNumber", 0, &["f0"]);
    reg(Some("Block"), "PathDeclared", 1, &["f0", "f1", "f2", "f3"]);
    reg(
        Some("Block"),
        "PathPainted",
        2,
        &["f0", "f1", "f2", "f3", "f4"],
    );
    reg(Some("Block"), "GradientFill", 0, &["f0"]);
    reg(Some("Block"), "StyleKey", 0, &["f0", "f1"]);
    reg(Some("Block"), "StyleWord", 0, &["f0"]);
    reg(Some("Block"), "StyleString", 1, &["f0"]);
    reg(
        Some("Block"),
        "HeadingAttrs",
        0,
        &["tocTitle", "number", "nonumber", "notoc"],
    );
    reg(Some("Block"), "ListItem", 0, &["f0", "f1"]);
    reg(Some("Block"), "DefGroup", 0, &["f0", "f1"]);
    reg(Some("Block"), "AlignDefault", 0, &[]);
    reg(Some("Block"), "AlignLeft", 1, &[]);
    reg(Some("Block"), "AlignCenter", 2, &[]);
    reg(Some("Block"), "AlignRight", 3, &[]);
    reg(
        Some("Block"),
        "Table",
        0,
        &[
            "aligns", "widths", "caption", "nonumber", "style", "header", "rows",
        ],
    );
    reg(Some("Block"), "ColumnAuto", 0, &[]);
    reg(Some("Block"), "ColumnZw", 1, &["f0"]);
    reg(Some("Block"), "ColumnAbs", 2, &["f0"]);
    reg(Some("Block"), "ColumnPercent", 3, &["f0"]);
    reg(
        Some("Block"),
        "Code",
        0,
        &[
            "lang", "numbers", "file", "caption", "diff", "lines", "nonumber",
        ],
    );
    reg(
        Some("Block"),
        "CodeLine",
        0,
        &["text", "number", "mark", "highlight", "callouts"],
    );
    reg(Some("Block"), "Added", 0, &[]);
    reg(Some("Block"), "Removed", 1, &[]);
    reg(Some("Block"), "Unchanged", 2, &[]);
    reg(
        Some("Block"),
        "Figure",
        0,
        &[
            "source", "web", "alt", "wrap", "width", "caption", "page", "rotate", "nonumber",
        ],
    );
    reg(Some("Block"), "WrapStart", 0, &[]);
    reg(Some("Block"), "WrapEnd", 1, &[]);
    reg(Some("Block"), "TocOutput", 0, &["f0"]);
    reg(Some("Block"), "IndexOutput", 1, &[]);
    reg(Some("Block"), "BibliographyOutput", 2, &[]);
    reg(Some("Block"), "CustomOutput", 3, &["f0", "f1"]);
    reg(Some("Block"), "BreakPage", 0, &[]);
    reg(Some("Block"), "BreakRecto", 1, &[]);
    reg(Some("Block"), "BreakVerso", 2, &[]);
    reg(Some("Block"), "BreakColumn", 3, &[]);
    reg(Some("Block"), "NoBreak", 0, &[]);
    reg(Some("Block"), "NoBreakLines", 1, &["f0"]);
    reg(Some("Block"), "NeedLines", 2, &["f0"]);
    reg(Some("Block"), "AdjustLines", 3, &["f0"]);

    // Layout (Golem.Emet.Builtins.layoutSource)
    reg(Some("Layout"), "Drawing", 0, &["f0", "f1", "f2", "f3"]);
    reg(Some("Layout"), "Path", 0, &["f0", "f1", "f2"]);
    reg(Some("Layout"), "Group", 1, &["f0", "f1"]);
    reg(Some("Layout"), "SolidFill", 0, &["f0"]);
    reg(Some("Layout"), "GradientFill", 1, &["f0"]);
    reg(Some("Layout"), "Stroke", 0, &["f0", "f1"]);
    reg(Some("Layout"), "MoveTo", 0, &["f0", "f1"]);
    reg(Some("Layout"), "LineTo", 1, &["f0", "f1"]);
    reg(
        Some("Layout"),
        "CurveTo",
        2,
        &["f0", "f1", "f2", "f3", "f4", "f5"],
    );
    reg(Some("Layout"), "ClosePath", 3, &[]);
    reg(
        Some("Layout"),
        "Matrix",
        0,
        &["f0", "f1", "f2", "f3", "f4", "f5"],
    );
    reg(Some("Layout"), "Rotate", 1, &["f0", "f1", "f2"]);
    reg(Some("Layout"), "Translate", 2, &["f0", "f1"]);

    // Host (Golem.Emet.Builtins.bundledHostSource)
    reg(Some("Host"), "ImportSite", 0, &[]);
    reg(Some("Host"), "ImportExports", 0, &[]);
    reg(Some("Host"), "Found", 0, &["f0"]);
    reg(Some("Host"), "Missing", 1, &["f0"]);
    reg(Some("Host"), "Unreadable", 2, &["f0"]);
    reg(Some("Host"), "TableSource", 0, &[]);
    reg(Some("Host"), "Diagnostic", 0, &[]);
    reg(Some("Host"), "TableMaterial", 0, &[]);
    reg(Some("Host"), "TableReady", 0, &["f0", "f1"]);
    reg(Some("Host"), "TableNotFound", 1, &["f0"]);
    reg(Some("Host"), "TableRejected", 2, &["f0"]);
    reg(Some("Host"), "VariableSource", 0, &[]);
    reg(Some("Host"), "BodySource", 0, &[]);
    reg(Some("Host"), "FrameSource", 0, &[]);
    reg(Some("Host"), "PrintingSource", 0, &[]);
    reg(Some("Host"), "NoteSource", 0, &[]);

    m
}

pub fn default_builtins() -> BTreeMap<String, BuiltinFnInfo> {
    let mut m = BTreeMap::new();
    let mut reg = |name: &str, arity: usize, kind: BuiltinKind| {
        m.insert(name.to_owned(), BuiltinFnInfo { arity, kind });
    };

    reg("div", 2, BuiltinKind::Div);
    reg("List.length", 1, BuiltinKind::Stub);
    reg("List.reverse", 1, BuiltinKind::Stub);
    reg("List.take", 2, BuiltinKind::Stub);
    reg("List.drop", 2, BuiltinKind::Stub);
    reg("List.range", 2, BuiltinKind::Stub);
    reg("List.concat", 1, BuiltinKind::Stub);
    reg("List.at", 2, BuiltinKind::Stub);
    reg("List.isEmpty", 1, BuiltinKind::Stub);
    reg("List.map", 2, BuiltinKind::Stub);
    reg("List.select", 2, BuiltinKind::Stub);
    reg("List.foldl", 3, BuiltinKind::Stub);
    reg("List.foldr", 3, BuiltinKind::Stub);
    reg("List.any", 2, BuiltinKind::Stub);
    reg("List.all", 2, BuiltinKind::Stub);
    reg("List.concatMap", 2, BuiltinKind::Stub);
    reg("List.zip", 2, BuiltinKind::Stub);

    reg("String.length", 1, BuiltinKind::Stub);
    reg("String.chars", 1, BuiltinKind::Stub);
    reg("String.fromChars", 1, BuiltinKind::Stub);
    reg("String.fromChar", 1, BuiltinKind::Stub);
    reg("String.join", 2, BuiltinKind::Stub);
    reg("String.split", 2, BuiltinKind::Stub);
    reg("String.lines", 1, BuiltinKind::Stub);
    reg("String.trim", 1, BuiltinKind::Stub);
    reg("String.startsWith", 2, BuiltinKind::Stub);
    reg("String.endsWith", 2, BuiltinKind::Stub);
    reg("String.contains", 2, BuiltinKind::Stub);
    reg("String.replace", 3, BuiltinKind::Stub);
    reg("String.take", 2, BuiltinKind::Stub);
    reg("String.drop", 2, BuiltinKind::Stub);
    reg("String.fromNat", 1, BuiltinKind::Stub);
    reg("String.fromInt", 1, BuiltinKind::Stub);
    reg("String.fromRat", 1, BuiltinKind::Stub);
    reg("String.toNat", 1, BuiltinKind::Stub);
    reg("String.toInt", 1, BuiltinKind::Stub);
    reg("String.all", 2, BuiltinKind::Stub);
    reg("String.any", 2, BuiltinKind::Stub);
    reg("String.map", 2, BuiltinKind::Stub);

    reg("Symbol.name", 1, BuiltinKind::Stub);
    reg("File.read", 1, BuiltinKind::Stub);

    reg("Inline.spanOf", 3, BuiltinKind::Stub);
    reg("Inline.at", 2, BuiltinKind::Stub);
    reg("Inline.inherit", 2, BuiltinKind::Stub);
    reg("Inline.call", 3, BuiltinKind::Stub);
    reg("Inline.text", 1, BuiltinKind::Stub);
    reg("Inline.ruby", 2, BuiltinKind::Stub);
    reg("Inline.style", 2, BuiltinKind::Stub);
    reg("Inline.color", 2, BuiltinKind::Stub);
    reg("Inline.kenten", 1, BuiltinKind::Stub);
    reg("Inline.tcy", 1, BuiltinKind::Stub);
    reg("Inline.note", 1, BuiltinKind::Stub);
    reg("Inline.unknownEmojiShortcode", 1, BuiltinKind::Stub);
    reg("Inline.unknownEmojiShortcodeAt", 2, BuiltinKind::Stub);
    reg("Inline.malformedNumberSugar", 2, BuiltinKind::Stub);
    reg("Inline.malformedRubySugar", 2, BuiltinKind::Stub);
    reg("Inline.unknownKunojiArgument", 1, BuiltinKind::Stub);
    reg("Inline.plain", 1, BuiltinKind::Stub);

    reg("Block.spanOf", 1, BuiltinKind::Stub);
    reg("Block.at", 2, BuiltinKind::Stub);
    reg("Block.inherit", 2, BuiltinKind::Stub);
    reg("Block.paragraph", 1, BuiltinKind::Stub);
    reg("Block.styled", 2, BuiltinKind::Stub);
    reg("Block.separator", 1, BuiltinKind::Stub);
    reg("Block.bullets", 1, BuiltinKind::Stub);
    reg("Block.numbered", 1, BuiltinKind::Stub);
    reg("Block.table", 2, BuiltinKind::Stub);
    reg("Block.definitions", 1, BuiltinKind::Stub);

    reg("Host.declareImport", 1, BuiltinKind::Stub);
    reg("Host.lookupImportExports", 1, BuiltinKind::Stub);
    reg("Host.bindImport", 1, BuiltinKind::Stub);
    reg("Host.readTable", 1, BuiltinKind::Stub);
    reg("Host.tableBlock", 1, BuiltinKind::Stub);
    reg("Host.reportDiagnostic", 1, BuiltinKind::Stub);
    reg("Host.bindVariable", 1, BuiltinKind::Stub);
    reg("Host.evaluateBody", 2, BuiltinKind::Stub);
    reg("Host.lookupFrameValue", 1, BuiltinKind::Stub);
    reg("Host.readPrintingContext", 1, BuiltinKind::Stub);
    reg("Host.lookupPrintingStyle", 1, BuiltinKind::Stub);
    reg("Host.registerNamedNote", 1, BuiltinKind::Stub);
    reg("Host.referenceNamedNote", 1, BuiltinKind::Stub);

    m
}
