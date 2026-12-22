//! NBT as commands write it (`{Tags:["a"],Pos:[0.5d,64.0d,0.5d]}`), and the
//! paths into it (`Inventory[{Slot:0b}].count`).

use crate::nbt::Tag;

/// Reads a command a piece at a time.
pub struct Reader<'a> {
    pub text: &'a str,
    pub at: usize,
}

type Res<T> = Result<T, String>;

impl<'a> Reader<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { text, at: 0 }
    }

    pub fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    pub fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    pub fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        Some(c)
    }

    pub fn eat(&mut self, c: char) -> bool {
        let hit = self.peek() == Some(c);
        if hit {
            self.at += c.len_utf8();
        }
        hit
    }

    pub fn expect(&mut self, c: char) -> Res<()> {
        if self.eat(c) { Ok(()) } else { Err(format!("Expected '{c}' at \"{}\"", self.rest().chars().take(20).collect::<String>())) }
    }

    pub fn space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.next();
        }
    }

    /// Letters, digits and `_-.+`, as the game takes a word without quotes.
    pub fn plain(&mut self) -> &'a str {
        let from = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+')) {
            self.next();
        }
        &self.text[from..self.at]
    }

    /// A name such as `minecraft:stone` or `#ns:path/to`.
    pub fn id(&mut self) -> &'a str {
        let from = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ':' | '#')) {
            self.next();
        }
        &self.text[from..self.at]
    }

    /// Text in quotes, if that is what comes next.
    pub fn quoted(&mut self) -> Res<Option<String>> {
        let Some(q @ ('"' | '\'')) = self.peek() else { return Ok(None) };
        self.next();
        let mut out = String::new();
        loop {
            match self.next() {
                None => return Err("A quote is never closed".to_owned()),
                Some(c) if c == q => return Ok(Some(out)),
                Some('\\') => match self.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('s') => out.push(' '),
                    Some(kind @ ('u' | 'x' | 'U')) => {
                        let digits = match kind { 'x' => 2, 'u' => 4, _ => 8 };
                        let hex: String = (0..digits).filter_map(|_| self.next()).collect();
                        out.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).ok_or("Not a character code")?);
                    }
                    Some(c) => out.push(c),
                    None => return Err("A quote is never closed".to_owned()),
                },
                Some(c) => out.push(c),
            }
        }
    }

    /// Text in quotes, or a plain word.
    pub fn string(&mut self) -> Res<String> {
        Ok(match self.quoted()? {
            Some(s) => s,
            None => self.plain().to_owned(),
        })
    }

    pub fn tag(&mut self) -> Res<Tag> {
        self.tag_at(0)
    }

    fn tag_at(&mut self, depth: u16) -> Res<Tag> {
        if depth > 256 {
            return Err("That NBT is nested too deep".to_owned());
        }
        self.space();
        match self.peek() {
            Some('{') => {
                self.next();
                let mut fields: Vec<(String, Tag)> = Vec::new();
                loop {
                    self.space();
                    if self.eat('}') {
                        return Ok(Tag::Compound(fields));
                    }
                    let key = self.string()?;
                    if key.is_empty() {
                        return Err("Expected a key".to_owned());
                    }
                    self.space();
                    self.expect(':')?;
                    let value = self.tag_at(depth + 1)?;
                    put(&mut fields, &key, value);
                    self.space();
                    if !self.eat(',') {
                        self.expect('}')?;
                        return Ok(Tag::Compound(fields));
                    }
                }
            }
            Some('[') => {
                self.next();
                self.space();
                let kind = ["B;", "I;", "L;"].into_iter().find(|k| self.rest().starts_with(k));
                if kind.is_some() {
                    self.at += 2;
                }
                let mut list = Vec::new();
                loop {
                    self.space();
                    if self.eat(']') {
                        break;
                    }
                    list.push(self.tag_at(depth + 1)?);
                    self.space();
                    if !self.eat(',') {
                        self.expect(']')?;
                        break;
                    }
                }
                let whole = |t: &Tag| number(t).map(|n| n as i64).ok_or("An array holds only numbers");
                Ok(match kind {
                    Some("B;") => Tag::ByteArray(list.iter().map(|t| whole(t).map(|n| n as u8)).collect::<Result<_, _>>()?),
                    Some("I;") => Tag::IntArray(list.iter().map(|t| whole(t).map(|n| n as i32)).collect::<Result<_, _>>()?),
                    Some(_) => Tag::LongArray(list.iter().map(|t| match t { Tag::Long(n) => Ok(*n), t => whole(t) }).collect::<Result<_, _>>()?),
                    None => Tag::List(list),
                })
            }
            Some('"' | '\'') => Ok(Tag::String(self.quoted()?.unwrap_or_default())),
            _ => {
                let word = self.plain();
                if word.is_empty() {
                    return Err(format!("Expected a value at \"{}\"", self.rest().chars().take(20).collect::<String>()));
                }
                Ok(scalar(word))
            }
        }
    }
}

/// A word without quotes: a number with its kind (`1b`, `2.5f`), true or false, or text.
fn scalar(word: &str) -> Tag {
    match word {
        "true" => return Tag::Byte(1),
        "false" => return Tag::Byte(0),
        _ => {}
    }
    // Not words such as `nan` or `infinity`, which Rust would read as numbers.
    if word.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.')) {
        let clean = word.replace('_', "");
        let (body, last) = clean.split_at(clean.len() - 1);
        let hit = match last {
            "b" | "B" => body.parse().ok().map(Tag::Byte),
            "s" | "S" => body.parse().ok().map(Tag::Short),
            "l" | "L" => body.parse().ok().map(Tag::Long),
            "f" | "F" => body.parse().ok().map(Tag::Float),
            "d" | "D" => body.parse().ok().map(Tag::Double),
            _ => clean.parse().ok().map(Tag::Int).or_else(|| (clean.contains(['.', 'e', 'E'])).then(|| clean.parse().ok().map(Tag::Double)).flatten()),
        };
        if let Some(tag) = hit {
            return tag;
        }
    }
    Tag::String(word.to_owned())
}

/// NBT from the whole of a text.
pub fn parse(text: &str) -> Res<Tag> {
    let mut r = Reader::new(text);
    let tag = r.tag()?;
    r.space();
    if r.rest().is_empty() { Ok(tag) } else { Err(format!("Unexpected \"{}\" after the NBT", r.rest())) }
}

/// Sets a field of a compound, where it was if it was there.
pub fn put(fields: &mut Vec<(String, Tag)>, key: &str, value: Tag) {
    match fields.iter_mut().find(|(k, _)| k == key) {
        Some(f) => f.1 = value,
        None => fields.push((key.to_owned(), value)),
    }
}

/// A number tag's value.
pub fn number(tag: &Tag) -> Option<f64> {
    Some(match tag {
        Tag::Byte(n) => f64::from(*n),
        Tag::Short(n) => f64::from(*n),
        Tag::Int(n) => f64::from(*n),
        Tag::Long(n) => *n as f64,
        Tag::Float(n) => f64::from(*n),
        Tag::Double(n) => *n,
        _ => return None,
    })
}

fn quote(s: &str) -> String {
    let q = if s.contains('"') && !s.contains('\'') { '\'' } else { '"' };
    let mut out = String::from(q);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c == q => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push(q);
    out
}

/// NBT as text, as `/data get` shows it.
pub fn print(tag: &Tag) -> String {
    let list = |open: &str, items: Vec<String>| format!("{open}{}]", items.join(", "));
    let whole = |n: f64, text: String| if n.is_finite() && !text.contains(['.', 'e', 'E']) { format!("{text}.0") } else { text };
    match tag {
        Tag::Byte(n) => format!("{n}b"),
        Tag::Short(n) => format!("{n}s"),
        Tag::Int(n) => n.to_string(),
        Tag::Long(n) => format!("{n}L"),
        Tag::Float(n) => whole(f64::from(*n), n.to_string()) + "f",
        Tag::Double(n) => whole(*n, n.to_string()) + "d",
        Tag::String(s) => quote(s),
        Tag::ByteArray(b) => list("[B; ", b.iter().map(|n| format!("{}B", *n as i8)).collect()),
        Tag::IntArray(b) => list("[I; ", b.iter().map(ToString::to_string).collect()),
        Tag::LongArray(b) => list("[L; ", b.iter().map(|n| format!("{n}L")).collect()),
        Tag::List(items) => list("[", items.iter().map(print).collect()),
        Tag::Compound(fields) => {
            let plain = |k: &str| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+'));
            format!("{{{}}}", fields.iter().map(|(k, v)| format!("{}: {}", if plain(k) { k.clone() } else { quote(k) }, print(v))).collect::<Vec<_>>().join(", "))
        }
    }
}

/// What a macro's `$(name)` becomes: text and numbers without quotes or the letter of their kind.
pub fn bare(tag: &Tag) -> String {
    match tag {
        Tag::String(s) => s.clone(),
        Tag::Byte(_) | Tag::Short(_) | Tag::Int(_) | Tag::Long(_) => number(tag).map(|n| format!("{}", n as i64)).unwrap_or_default(),
        Tag::Float(n) => n.to_string(),
        Tag::Double(n) => n.to_string(),
        other => print(other),
    }
}

/// Whether `have` holds all that `want` does (the game's `compareNbt`): a compound's
/// fields, and for each of a list's entries one like it.
pub fn covers(want: &Tag, have: &Tag) -> bool {
    match (want, have) {
        (Tag::Compound(w), Tag::Compound(_)) => w.iter().all(|(k, v)| have.get(k).is_some_and(|h| covers(v, h))),
        (Tag::List(w), Tag::List(h)) => if w.is_empty() { h.is_empty() } else { w.iter().all(|v| h.iter().any(|x| covers(v, x))) },
        _ => want == have,
    }
}

/// Puts `from`'s fields over `into`'s, compounds within them likewise (`/data merge`).
pub fn merge(into: &mut Tag, from: &Tag) {
    let (Tag::Compound(have), Tag::Compound(new)) = (&mut *into, from) else {
        *into = from.clone();
        return;
    };
    for (key, value) in new {
        match have.iter_mut().find(|(k, _)| k == key) {
            Some((_, old @ Tag::Compound(_))) if matches!(value, Tag::Compound(_)) => merge(old, value),
            Some((_, old)) => *old = value.clone(),
            None => have.push((key.clone(), value.clone())),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Step {
    Key(String),
    /// `name{...}`: the field, if it holds this.
    KeyLike(String, Tag),
    Index(i32),
    All,
    /// `[{...}]`: each of a list's entries that hold this.
    Like(Tag),
    /// `{...}` at the start: the whole, if it holds this.
    Root(Tag),
}

/// A way into NBT.
#[derive(Debug, Clone, PartialEq)]
pub struct Path(Vec<Step>);

impl Path {
    /// Reads a path, up to a space outside its brackets.
    pub fn read(r: &mut Reader<'_>) -> Res<Self> {
        r.space();
        let mut steps = Vec::new();
        while let Some(c) = r.peek().filter(|c| !c.is_whitespace()) {
            match c {
                '{' if steps.is_empty() => steps.push(Step::Root(r.tag()?)),
                '[' => {
                    r.next();
                    steps.push(match r.peek() {
                        Some(']') => Step::All,
                        Some('{') => Step::Like(r.tag()?),
                        _ => Step::Index(r.plain().parse().map_err(|_| "Not a place in a list")?),
                    });
                    r.expect(']')?;
                }
                _ => {
                    let key = match r.quoted()? {
                        Some(k) => k,
                        None => {
                            let from = r.at;
                            while r.peek().is_some_and(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '[' | ']' | '.' | '{' | '}')) {
                                r.next();
                            }
                            r.text[from..r.at].to_owned()
                        }
                    };
                    if key.is_empty() {
                        return Err("Not a path into NBT".to_owned());
                    }
                    steps.push(if r.peek() == Some('{') { Step::KeyLike(key, r.tag()?) } else { Step::Key(key) });
                }
            }
            match r.peek() {
                Some('.') => {
                    r.next();
                }
                Some('[') | None => {}
                Some(c) if c.is_whitespace() => {}
                Some(_) => return Err("Not a path into NBT".to_owned()),
            }
        }
        if steps.is_empty() { Err("A path into the NBT is missing".to_owned()) } else { Ok(Self(steps)) }
    }

    /// Everything the path leads to.
    pub fn get(&self, root: &Tag) -> Vec<Tag> {
        let mut found = Vec::new();
        walk(root, &self.0, &mut found);
        found
    }

    /// Changes everything the path leads to, making what is missing on the way
    /// (`empty` at the end of it) with `make`. Returns how many `f` changed.
    pub fn edit(&self, root: &mut Tag, make: Option<&Tag>, f: &mut dyn FnMut(&mut Tag) -> bool) -> usize {
        edit(root, &self.0, make, f)
    }

    /// Sets everything the path leads to. Returns how many changed.
    pub fn set(&self, root: &mut Tag, value: &Tag) -> usize {
        self.edit(root, Some(value), &mut |tag| {
            let new = *tag != *value;
            tag.clone_from(value);
            new
        })
    }

    /// Takes away everything the path leads to. Returns how many there were.
    pub fn remove(&self, root: &mut Tag) -> usize {
        let Some((last, way)) = self.0.split_last() else { return 0 };
        let mut gone = 0;
        edit(root, way, None, &mut |tag| {
            let before = gone;
            match (last, tag) {
                (Step::Key(key), Tag::Compound(fields)) => fields.retain(|(k, _)| k != key || { gone += 1; false }),
                (Step::KeyLike(key, like), Tag::Compound(fields)) => fields.retain(|(k, v)| k != key || !covers(like, v) || { gone += 1; false }),
                (Step::Root(like), tag) if covers(like, tag) => {
                    *tag = Tag::Compound(Vec::new());
                    gone += 1;
                }
                (step, tag) => {
                    let mut all = entries(tag);
                    let len = all.len();
                    match step {
                        Step::All => all.clear(),
                        Step::Like(like) => all.retain(|t| !covers(like, t)),
                        Step::Index(i) => {
                            if let Some(i) = place(*i, len) {
                                all.remove(i);
                            }
                        }
                        _ => {}
                    }
                    if all.len() != len {
                        gone += len - all.len();
                        rebuild(tag, all);
                    }
                }
            }
            gone != before
        });
        gone
    }
}

/// Where in a list of `len` an index is, counted from the end when below zero.
pub fn place(i: i32, len: usize) -> Option<usize> {
    let at = if i < 0 { i64::from(i) + len as i64 } else { i64::from(i) };
    usize::try_from(at).ok().filter(|i| *i < len)
}

/// What a list or an array holds.
pub fn entries(tag: &Tag) -> Vec<Tag> {
    match tag {
        Tag::List(l) => l.clone(),
        Tag::ByteArray(b) => b.iter().map(|n| Tag::Byte(*n as i8)).collect(),
        Tag::IntArray(b) => b.iter().map(|n| Tag::Int(*n)).collect(),
        Tag::LongArray(b) => b.iter().map(|n| Tag::Long(*n)).collect(),
        _ => Vec::new(),
    }
}

/// As [`entries`], but out of a list rather than copied from it: [`rebuild`] puts them back.
pub fn take_entries(tag: &mut Tag) -> Vec<Tag> {
    match tag {
        Tag::List(l) => std::mem::take(l),
        other => entries(other),
    }
}

/// Copies what a path leads to, and only that.
fn walk(tag: &Tag, steps: &[Step], found: &mut Vec<Tag>) {
    let Some((step, rest)) = steps.split_first() else {
        found.push(tag.clone());
        return;
    };
    let each = |all: &[Tag], found: &mut Vec<Tag>| match step {
        Step::Index(i) => {
            if let Some(i) = place(*i, all.len()) {
                walk(&all[i], rest, found);
            }
        }
        Step::Like(like) => all.iter().filter(|t| covers(like, t)).for_each(|t| walk(t, rest, found)),
        _ => all.iter().for_each(|t| walk(t, rest, found)),
    };
    match step {
        Step::Key(k) => {
            if let Some(t) = tag.get(k) {
                walk(t, rest, found);
            }
        }
        Step::KeyLike(k, like) => {
            if let Some(t) = tag.get(k).filter(|t| covers(like, t)) {
                walk(t, rest, found);
            }
        }
        Step::Root(like) => {
            if covers(like, tag) {
                walk(tag, rest, found);
            }
        }
        _ => match tag {
            Tag::List(all) => each(all, found),
            other => each(&entries(other), found),
        },
    }
}

/// A list or array with new contents, an array still where they fit it.
pub fn rebuild(tag: &mut Tag, all: Vec<Tag>) {
    let whole = |t: &Tag| number(t).unwrap_or(0.0) as i64;
    *tag = match tag {
        Tag::ByteArray(_) => Tag::ByteArray(all.iter().map(|t| whole(t) as u8).collect()),
        Tag::IntArray(_) => Tag::IntArray(all.iter().map(|t| whole(t) as i32).collect()),
        Tag::LongArray(_) => Tag::LongArray(all.iter().map(|t| if let Tag::Long(n) = t { *n } else { whole(t) }).collect()),
        _ => Tag::List(all),
    };
}

fn edit(tag: &mut Tag, steps: &[Step], make: Option<&Tag>, f: &mut dyn FnMut(&mut Tag) -> bool) -> usize {
    let Some((step, rest)) = steps.split_first() else { return usize::from(f(tag)) };
    // What a missing field starts as: what the next step looks into, or the last one's own.
    let fresh = |make: &Tag| match rest.first() {
        None => make.clone(),
        Some(Step::Index(_) | Step::All | Step::Like(_)) => Tag::List(Vec::new()),
        Some(_) => Tag::Compound(Vec::new()),
    };
    match step {
        Step::Key(key) | Step::KeyLike(key, _) => {
            let Tag::Compound(fields) = tag else { return 0 };
            let like = if let Step::KeyLike(_, like) = step { Some(like) } else { None };
            if !fields.iter().any(|(k, _)| k == key) {
                let Some(make) = make else { return 0 };
                fields.push((key.clone(), like.cloned().unwrap_or_else(|| fresh(make))));
                // Made just now with its value: that is a change even if `f` finds nothing to do.
                let new = fields.last_mut().map(|(_, v)| v);
                return new.map_or(0, |v| edit(v, rest, Some(make), f).max(usize::from(rest.is_empty())));
            }
            fields.iter_mut().filter(|(k, v)| k == key && like.is_none_or(|l| covers(l, v))).map(|(_, v)| edit(v, rest, make, f)).sum()
        }
        Step::Root(like) => if covers(like, tag) { edit(tag, rest, make, f) } else { 0 },
        Step::Index(_) | Step::All | Step::Like(_) => {
            if !matches!(tag, Tag::List(_) | Tag::ByteArray(_) | Tag::IntArray(_) | Tag::LongArray(_)) {
                return 0;
            }
            let is_list = matches!(tag, Tag::List(_));
            let mut all = take_entries(tag);
            let mut changed = 0;
            let which: Vec<usize> = match step {
                Step::Index(i) => place(*i, all.len()).into_iter().collect(),
                Step::Like(like) => (0..all.len()).filter(|i| covers(like, &all[*i])).collect(),
                _ => (0..all.len()).collect(),
            };
            if which.is_empty() {
                // An empty list all of which is asked for, or one with nothing like it, gets one.
                let new = match (step, make) {
                    (Step::Like(like), Some(_)) => like.clone(),
                    (Step::All, Some(make)) => fresh(make),
                    _ => {
                        if is_list {
                            *tag = Tag::List(all);
                        }
                        return 0;
                    }
                };
                all.push(new);
                let last = all.len() - 1;
                changed = edit(&mut all[last], rest, make, f).max(usize::from(rest.is_empty()));
            }
            for i in which {
                changed += edit(&mut all[i], rest, make, f);
            }
            if changed > 0 || is_list {
                rebuild(tag, all);
            }
            changed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nbt_goes_to_text_and_back() {
        let text = r#"{a: 1b, b: [1.5d, 2.0d], "odd key": 'say "hi"', deep: {x: [I; 1, 2], l: 5L, f: 0.25f}, s: 3s, n: -7}"#;
        let tag = parse(text).unwrap();
        assert_eq!(print(&tag), text);
        assert_eq!(parse("{t:true,w:hello,n:1e3,v:nan}").unwrap(), parse(r#"{t:1b,w:"hello",n:1000.0d,v:"nan"}"#).unwrap());
        for bad in ["{a:1", "{a}", "[1,2", "{a:1} x", "\"open", "{:1}"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn paths_find_set_and_take_away() {
        let mut t = parse("{a:{b:[{n:1},{n:2,k:1b},{n:3}]},arr:[I;4,5,6]}").unwrap();
        let path = |p: &str| Path::read(&mut Reader::new(p)).unwrap();
        let show = |v: Vec<Tag>| v.iter().map(print).collect::<Vec<_>>().join("|");
        assert_eq!(show(path("a.b[].n").get(&t)), "1|2|3");
        assert_eq!(show(path("a.b[-1].n").get(&t)), "3");
        assert_eq!(show(path("a.b[{k:1b}].n").get(&t)), "2");
        assert_eq!(show(path("arr[1]").get(&t)), "5");
        assert!(path("a.b[7]").get(&t).is_empty());
        assert_eq!(path("a.b[].n").set(&mut t, &Tag::Int(2)), 2, "one was 2 already");
        assert_eq!(path("new.deep.x").set(&mut t, &Tag::Int(9)), 1, "made on the way");
        assert_eq!(show(path("new").get(&t)), "{deep: {x: 9}}");
        assert_eq!(path("a.b[0]").remove(&mut t), 1);
        assert_eq!(path("arr[0]").remove(&mut t), 1);
        assert_eq!(print(&t), "{a: {b: [{n: 2, k: 1b}, {n: 2}]}, arr: [I; 5, 6], new: {deep: {x: 9}}}");
    }

    #[test]
    fn one_nbt_covers_another() {
        let have = parse("{a:1,l:[{x:1,y:2},{x:3}]}").unwrap();
        for (want, yes) in [("{a:1}", true), ("{a:1b}", false), ("{l:[{x:3}]}", true), ("{l:[{x:4}]}", false), ("{l:[]}", false), ("{}", true)] {
            assert_eq!(covers(&parse(want).unwrap(), &have), yes, "{want}");
        }
    }
}
