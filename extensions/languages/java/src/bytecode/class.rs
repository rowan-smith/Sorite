//! A bounded reader of JVM class files (JVMS chapter 4): the constant
//! pool, the class header, fields, methods and the attributes an IDE
//! shows (`Code` with its exception table, `LineNumberTable`,
//! `LocalVariableTable`, `SourceFile`, `Signature`, `Exceptions`). Every
//! read is bounds-checked; damaged input is an error, never a panic.

use std::fmt;

/// A class file that cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Malformed(pub String);

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub type Result<T> = std::result::Result<T, Malformed>;

pub(crate) fn bad<T>(why: impl Into<String>) -> Result<T> {
    Err(Malformed(why.into()))
}

/// Code longer than this is refused (the JVM allows 65,535 bytes).
pub const MAX_CODE: usize = 65_535;
/// More members than this in one class is refused.
const MAX_MEMBERS: usize = 65_535;

/// Big-endian reads within a slice.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn left(&self) -> usize {
        self.bytes.len() - self.pos
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.left() {
            return bad("the class file ends early");
        }
        let out = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    pub fn u1(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u2(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn u4(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn i4(&mut self) -> Result<i32> {
        Ok(self.u4()? as i32)
    }

    pub fn skip_to_alignment(&mut self, align: usize) -> Result<()> {
        let pad = (align - self.pos % align) % align;
        self.take(pad).map(|_| ())
    }
}

/// One constant pool entry.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    /// Index 0 and the slot after a long or double.
    Unusable,
    Utf8(String),
    Integer(i32),
    Float(f32),
    Long(i64),
    Double(f64),
    Class(u16),
    String(u16),
    FieldRef(u16, u16),
    MethodRef(u16, u16),
    InterfaceMethodRef(u16, u16),
    NameAndType(u16, u16),
    MethodHandle(u8, u16),
    MethodType(u16),
    Dynamic(u16, u16),
    InvokeDynamic(u16, u16),
    Module(u16),
    Package(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handler {
    pub start: u16,
    pub end: u16,
    pub handler: u16,
    /// Constant pool index of the caught class; 0 catches everything
    /// (`finally`).
    pub catch_type: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalVariable {
    pub start: u16,
    pub length: u16,
    pub name: String,
    pub descriptor: String,
    pub index: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Code {
    pub max_stack: u16,
    pub max_locals: u16,
    pub code: Vec<u8>,
    pub handlers: Vec<Handler>,
    /// (start pc, source line), as recorded.
    pub lines: Vec<(u16, u16)>,
    pub locals: Vec<LocalVariable>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub access: u16,
    pub name: String,
    pub descriptor: String,
    pub signature: Option<String>,
    pub code: Option<Code>,
    /// Declared exceptions (methods).
    pub throws: Vec<String>,
    /// `ConstantValue` (fields), rendered.
    pub constant: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassFile {
    pub minor: u16,
    pub major: u16,
    pub pool: Vec<Constant>,
    pub access: u16,
    /// Internal name (`com/acme/App`).
    pub name: String,
    pub super_name: Option<String>,
    pub interfaces: Vec<String>,
    pub fields: Vec<Member>,
    pub methods: Vec<Member>,
    pub source_file: Option<String>,
    pub signature: Option<String>,
}

pub const ACC_PUBLIC: u16 = 0x0001;
pub const ACC_PRIVATE: u16 = 0x0002;
pub const ACC_PROTECTED: u16 = 0x0004;
pub const ACC_STATIC: u16 = 0x0008;
pub const ACC_FINAL: u16 = 0x0010;
pub const ACC_SYNCHRONIZED: u16 = 0x0020;
pub const ACC_VOLATILE: u16 = 0x0040;
pub const ACC_BRIDGE: u16 = 0x0040;
pub const ACC_TRANSIENT: u16 = 0x0080;
pub const ACC_VARARGS: u16 = 0x0080;
pub const ACC_NATIVE: u16 = 0x0100;
pub const ACC_INTERFACE: u16 = 0x0200;
pub const ACC_ABSTRACT: u16 = 0x0400;
pub const ACC_SYNTHETIC: u16 = 0x1000;
pub const ACC_ANNOTATION: u16 = 0x2000;
pub const ACC_ENUM: u16 = 0x4000;
pub const ACC_MODULE: u16 = 0x8000;

impl ClassFile {
    /// Read a whole class file.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        if r.u4()? != 0xCAFE_BABE {
            return bad("not a class file (no CAFEBABE)");
        }
        let minor = r.u2()?;
        let major = r.u2()?;
        if !(45..=80).contains(&major) {
            return bad(format!("unsupported class file version {major}.{minor}"));
        }
        let count = r.u2()? as usize;
        if count == 0 {
            return bad("empty constant pool");
        }
        let mut pool = Vec::with_capacity(count.min(r.left() / 3 + 1));
        pool.push(Constant::Unusable);
        while pool.len() < count {
            let tag = r.u1()?;
            let entry = match tag {
                1 => {
                    let len = r.u2()? as usize;
                    Constant::Utf8(modified_utf8(r.take(len)?))
                }
                3 => Constant::Integer(r.i4()?),
                4 => Constant::Float(f32::from_bits(r.u4()?)),
                5 | 6 => {
                    let high = r.u4()? as u64;
                    let low = r.u4()? as u64;
                    let bits = (high << 32) | low;
                    let value = if tag == 5 {
                        Constant::Long(bits as i64)
                    } else {
                        Constant::Double(f64::from_bits(bits))
                    };
                    pool.push(value);
                    if pool.len() < count {
                        pool.push(Constant::Unusable);
                    }
                    continue;
                }
                7 => Constant::Class(r.u2()?),
                8 => Constant::String(r.u2()?),
                9 => Constant::FieldRef(r.u2()?, r.u2()?),
                10 => Constant::MethodRef(r.u2()?, r.u2()?),
                11 => Constant::InterfaceMethodRef(r.u2()?, r.u2()?),
                12 => Constant::NameAndType(r.u2()?, r.u2()?),
                15 => Constant::MethodHandle(r.u1()?, r.u2()?),
                16 => Constant::MethodType(r.u2()?),
                17 => Constant::Dynamic(r.u2()?, r.u2()?),
                18 => Constant::InvokeDynamic(r.u2()?, r.u2()?),
                19 => Constant::Module(r.u2()?),
                20 => Constant::Package(r.u2()?),
                other => return bad(format!("unknown constant pool tag {other}")),
            };
            pool.push(entry);
        }
        let mut class = ClassFile {
            minor,
            major,
            pool,
            access: 0,
            name: String::new(),
            super_name: None,
            interfaces: Vec::new(),
            fields: Vec::new(),
            methods: Vec::new(),
            source_file: None,
            signature: None,
        };
        class.access = r.u2()?;
        class.name = class.class_name(r.u2()?)?;
        let super_index = r.u2()?;
        class.super_name = if super_index == 0 {
            None
        } else {
            Some(class.class_name(super_index)?)
        };
        let interfaces = r.u2()? as usize;
        for _ in 0..interfaces {
            let name = class.class_name(r.u2()?)?;
            class.interfaces.push(name);
        }
        class.fields = class.members(&mut r, false)?;
        class.methods = class.members(&mut r, true)?;
        let attributes = r.u2()?;
        for _ in 0..attributes {
            let (name, body) = class.attribute(&mut r)?;
            let mut a = Reader::new(body);
            match name.as_str() {
                "SourceFile" => class.source_file = Some(class.utf8(a.u2()?)?.to_owned()),
                "Signature" => class.signature = Some(class.utf8(a.u2()?)?.to_owned()),
                _ => {}
            }
        }
        Ok(class)
    }

    fn members(&self, r: &mut Reader<'_>, methods: bool) -> Result<Vec<Member>> {
        let count = r.u2()? as usize;
        if count > MAX_MEMBERS {
            return bad("too many members");
        }
        let mut out = Vec::with_capacity(count.min(r.left() / 8 + 1));
        for _ in 0..count {
            let access = r.u2()?;
            let name = self.utf8(r.u2()?)?.to_owned();
            let descriptor = self.utf8(r.u2()?)?.to_owned();
            let mut member = Member {
                access,
                name,
                descriptor,
                signature: None,
                code: None,
                throws: Vec::new(),
                constant: None,
            };
            let attributes = r.u2()?;
            for _ in 0..attributes {
                let (name, body) = self.attribute(r)?;
                let mut a = Reader::new(body);
                match name.as_str() {
                    "Code" if methods => member.code = Some(self.code(&mut a)?),
                    "Signature" => member.signature = Some(self.utf8(a.u2()?)?.to_owned()),
                    "Exceptions" if methods => {
                        let n = a.u2()?;
                        for _ in 0..n {
                            member.throws.push(self.class_name(a.u2()?)?);
                        }
                    }
                    "ConstantValue" if !methods => {
                        member.constant = Some(self.constant_text(a.u2()?)?);
                    }
                    _ => {}
                }
            }
            out.push(member);
        }
        Ok(out)
    }

    fn attribute<'a>(&self, r: &mut Reader<'a>) -> Result<(String, &'a [u8])> {
        let name = self.utf8(r.u2()?)?.to_owned();
        let len = r.u4()? as usize;
        Ok((name, r.take(len)?))
    }

    fn code(&self, a: &mut Reader<'_>) -> Result<Code> {
        let max_stack = a.u2()?;
        let max_locals = a.u2()?;
        let len = a.u4()? as usize;
        if len == 0 || len > MAX_CODE {
            return bad(format!("a method has {len} bytes of code"));
        }
        let code = a.take(len)?.to_vec();
        let handlers_count = a.u2()?;
        let mut handlers = Vec::new();
        for _ in 0..handlers_count {
            handlers.push(Handler {
                start: a.u2()?,
                end: a.u2()?,
                handler: a.u2()?,
                catch_type: a.u2()?,
            });
        }
        let mut out = Code {
            max_stack,
            max_locals,
            code,
            handlers,
            lines: Vec::new(),
            locals: Vec::new(),
        };
        let attributes = a.u2()?;
        for _ in 0..attributes {
            let (name, body) = self.attribute(a)?;
            let mut b = Reader::new(body);
            match name.as_str() {
                "LineNumberTable" => {
                    let n = b.u2()?;
                    for _ in 0..n {
                        out.lines.push((b.u2()?, b.u2()?));
                    }
                }
                "LocalVariableTable" => {
                    let n = b.u2()?;
                    for _ in 0..n {
                        out.locals.push(LocalVariable {
                            start: b.u2()?,
                            length: b.u2()?,
                            name: self.utf8(b.u2()?)?.to_owned(),
                            descriptor: self.utf8(b.u2()?)?.to_owned(),
                            index: b.u2()?,
                        });
                    }
                }
                _ => {}
            }
        }
        out.lines.sort_unstable();
        Ok(out)
    }

    pub fn constant(&self, index: u16) -> Result<&Constant> {
        match self.pool.get(index as usize) {
            Some(Constant::Unusable) | None => bad(format!("bad constant pool index {index}")),
            Some(c) => Ok(c),
        }
    }

    pub fn utf8(&self, index: u16) -> Result<&str> {
        match self.constant(index)? {
            Constant::Utf8(s) => Ok(s),
            _ => bad(format!("constant {index} is not text")),
        }
    }

    pub fn class_name(&self, index: u16) -> Result<String> {
        match self.constant(index)? {
            Constant::Class(name) => Ok(self.utf8(*name)?.to_owned()),
            _ => bad(format!("constant {index} is not a class")),
        }
    }

    fn name_and_type(&self, index: u16) -> Result<(&str, &str)> {
        match self.constant(index)? {
            Constant::NameAndType(n, t) => Ok((self.utf8(*n)?, self.utf8(*t)?)),
            _ => bad(format!("constant {index} is not a name and type")),
        }
    }

    /// A constant as an instruction operand (`java/lang/String.valueOf:(I)…`,
    /// `"text"`, `42`).
    pub fn constant_text(&self, index: u16) -> Result<String> {
        Ok(match self.constant(index)? {
            Constant::Utf8(s) => quote(s),
            Constant::Integer(v) => v.to_string(),
            Constant::Float(v) => format!("{v:?}f"),
            Constant::Long(v) => format!("{v}L"),
            Constant::Double(v) => format!("{v:?}d"),
            Constant::Class(_) => format!("class {}", self.class_name(index)?),
            Constant::String(s) => quote(self.utf8(*s)?),
            Constant::FieldRef(c, nt)
            | Constant::MethodRef(c, nt)
            | Constant::InterfaceMethodRef(c, nt) => {
                let (name, ty) = self.name_and_type(*nt)?;
                format!("{}.{name}:{ty}", self.class_name(*c)?)
            }
            Constant::NameAndType(..) => {
                let (name, ty) = self.name_and_type(index)?;
                format!("{name}:{ty}")
            }
            Constant::MethodHandle(kind, reference) => {
                format!("{} {}", handle_kind(*kind), self.constant_text(*reference)?)
            }
            Constant::MethodType(d) => format!("methodtype {}", self.utf8(*d)?),
            Constant::Dynamic(bootstrap, nt) | Constant::InvokeDynamic(bootstrap, nt) => {
                let (name, ty) = self.name_and_type(*nt)?;
                format!("#{bootstrap}:{name}:{ty}")
            }
            Constant::Module(n) | Constant::Package(n) => self.utf8(*n)?.to_owned(),
            Constant::Unusable => return bad("unusable constant"),
        })
    }

    /// Dotted class name (`com.acme.App$Inner`).
    pub fn dotted(&self) -> String {
        self.name.replace('/', ".")
    }

    pub fn kind(&self) -> &'static str {
        if self.access & ACC_MODULE != 0 {
            "module"
        } else if self.access & ACC_ANNOTATION != 0 {
            "annotation"
        } else if self.access & ACC_INTERFACE != 0 {
            "interface"
        } else if self.access & ACC_ENUM != 0 {
            "enum"
        } else if self.super_name.as_deref() == Some("java/lang/Record") {
            "record"
        } else {
            "class"
        }
    }

    /// The source path the compiler recorded: the package folder and
    /// the `SourceFile` attribute (`com/acme/App.java`).
    pub fn source_path(&self) -> Option<String> {
        let file = self.source_file.as_deref()?;
        if file.contains(['/', '\\']) || file.is_empty() {
            return None;
        }
        Some(match self.name.rsplit_once('/') {
            Some((package, _)) => format!("{package}/{file}"),
            None => file.to_owned(),
        })
    }

    /// Java version that produced it (major 52 = Java 8).
    pub fn java_version(&self) -> String {
        match self.major {
            45..=48 => format!("1.{}", self.major - 44),
            m => (m - 44).to_string(),
        }
    }
}

fn handle_kind(kind: u8) -> &'static str {
    match kind {
        1 => "REF_getField",
        2 => "REF_getStatic",
        3 => "REF_putField",
        4 => "REF_putStatic",
        5 => "REF_invokeVirtual",
        6 => "REF_invokeStatic",
        7 => "REF_invokeSpecial",
        8 => "REF_newInvokeSpecial",
        9 => "REF_invokeInterface",
        _ => "REF_unknown",
    }
}

/// A string literal with escapes, bounded for display.
fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for (i, c) in s.chars().enumerate() {
        if i >= 200 {
            out.push('…');
            break;
        }
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Decode the JVM's modified UTF-8 (two-byte NUL, surrogate pairs as two
/// three-byte sequences); anything invalid becomes U+FFFD.
pub fn modified_utf8(bytes: &[u8]) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b & 0x80 == 0 {
            units.push(b as u16);
            i += 1;
        } else if b & 0xE0 == 0xC0 && i + 1 < bytes.len() {
            units.push((((b & 0x1F) as u16) << 6) | (bytes[i + 1] & 0x3F) as u16);
            i += 2;
        } else if b & 0xF0 == 0xE0 && i + 2 < bytes.len() {
            units.push(
                (((b & 0x0F) as u16) << 12)
                    | (((bytes[i + 1] & 0x3F) as u16) << 6)
                    | (bytes[i + 2] & 0x3F) as u16,
            );
            i += 3;
        } else {
            units.push(0xFFFD);
            i += 1;
        }
    }
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modified_utf8_decodes_nul_and_surrogates() {
        assert_eq!(modified_utf8(b"a\xC0\x80b"), "a\0b");
        // U+1F600 as a surrogate pair, each in three bytes.
        assert_eq!(modified_utf8(b"\xED\xA0\xBD\xED\xB8\x80"), "\u{1F600}");
        assert_eq!(modified_utf8(b"\xFF"), "\u{FFFD}");
    }

    #[test]
    fn truncated_and_foreign_input_is_refused() {
        assert!(ClassFile::parse(b"").is_err());
        assert!(ClassFile::parse(b"\xCA\xFE\xBA\xBE\0\0").is_err());
        assert!(ClassFile::parse(b"PK\x03\x04").is_err());
    }
}
