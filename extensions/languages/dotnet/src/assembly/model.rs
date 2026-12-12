//! Types, members and names of one assembly, resolved from its tables.

use std::collections::HashMap;
use std::ops::Range;

use super::metadata::{CodedKind, Image, Metadata, table};
use super::reader::{Malformed, Reader, Result, bad};

/// Deepest nesting of types, scopes or signatures followed.
pub const MAX_DEPTH: usize = 16;

#[derive(Debug, Clone)]
pub struct TypeInfo {
    pub rid: u32,
    pub namespace: String,
    pub name: String,
    pub flags: u32,
    pub extends: u32,
    pub enclosing: Option<u32>,
    pub fields: Range<u32>,
    pub methods: Range<u32>,
}

impl TypeInfo {
    pub fn kind(&self, asm: &Assembly<'_>) -> &'static str {
        if self.flags & 0x20 != 0 {
            return "interface";
        }
        match asm.type_ref_name(self.extends).ok().as_deref() {
            Some("System.ValueType") => "struct",
            Some("System.Enum") => "enum",
            Some("System.MulticastDelegate") => "delegate",
            _ => "class",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MethodInfo {
    pub rid: u32,
    pub owner: u32,
    pub name: String,
    pub flags: u16,
    pub impl_flags: u16,
    pub rva: u32,
    pub signature: u32,
    pub params: Range<u32>,
}

#[derive(Debug, Clone)]
pub struct FieldInfo {
    pub rid: u32,
    pub owner: u32,
    pub name: String,
    pub flags: u16,
    pub signature: u32,
}

#[derive(Debug, Clone)]
pub struct PropertyInfo {
    pub owner: u32,
    pub name: String,
    pub signature: u32,
}

/// One assembly's metadata, read and indexed.
#[derive(Debug)]
pub struct Assembly<'a> {
    pub image: Image<'a>,
    pub md: Metadata<'a>,
    pub name: String,
    pub version: String,
    pub references: Vec<String>,
    pub types: Vec<TypeInfo>,
    pub methods: Vec<MethodInfo>,
    pub fields: Vec<FieldInfo>,
    pub properties: Vec<PropertyInfo>,
    /// Generic parameter names by owner (table, row).
    generics: HashMap<(usize, u32), Vec<String>>,
}

/// The rows `list..next` of a member list column, checked.
fn run(start: u32, next: u32, rows: u32) -> Result<Range<u32>> {
    let end = next.min(rows + 1);
    if start == 0 || start > rows + 1 || start > end {
        return bad("a member list is out of order");
    }
    Ok(start..end)
}

impl<'a> Assembly<'a> {
    pub fn read(bytes: &'a [u8]) -> Result<Self> {
        let image = Image::parse(bytes)?;
        let md = image.metadata()?;
        let (name, version) = if md.rows[table::ASSEMBLY] > 0 {
            let v = |c| md.get(table::ASSEMBLY, 1, c);
            (
                md.string(md.get(table::ASSEMBLY, 1, 7)?)?.to_owned(),
                format!("{}.{}.{}.{}", v(1)?, v(2)?, v(3)?, v(4)?),
            )
        } else if md.rows[table::MODULE] > 0 {
            (
                md.string(md.get(table::MODULE, 1, 1)?)?.to_owned(),
                String::new(),
            )
        } else {
            return bad("the assembly has no module");
        };
        let mut references = Vec::new();
        for rid in 1..=md.rows[table::ASSEMBLY_REF] {
            let v = |c| md.get(table::ASSEMBLY_REF, rid, c);
            references.push(format!(
                "{} {}.{}.{}.{}",
                md.string(v(6)?)?,
                v(0)?,
                v(1)?,
                v(2)?,
                v(3)?
            ));
        }
        let mut nesting = HashMap::new();
        for rid in 1..=md.rows[table::NESTED_CLASS] {
            nesting.insert(
                md.get(table::NESTED_CLASS, rid, 0)?,
                md.get(table::NESTED_CLASS, rid, 1)?,
            );
        }
        let type_rows = md.rows[table::TYPE_DEF];
        let mut types = Vec::with_capacity(type_rows as usize);
        for rid in 1..=type_rows {
            let next = |col| {
                if rid == type_rows {
                    Ok(u32::MAX)
                } else {
                    md.get(table::TYPE_DEF, rid + 1, col)
                }
            };
            types.push(TypeInfo {
                rid,
                flags: md.get(table::TYPE_DEF, rid, 0)?,
                name: md.string(md.get(table::TYPE_DEF, rid, 1)?)?.to_owned(),
                namespace: md.string(md.get(table::TYPE_DEF, rid, 2)?)?.to_owned(),
                extends: md.get(table::TYPE_DEF, rid, 3)?,
                enclosing: nesting.get(&rid).copied(),
                fields: run(
                    md.get(table::TYPE_DEF, rid, 4)?,
                    next(4)?,
                    md.rows[table::FIELD],
                )?,
                methods: run(
                    md.get(table::TYPE_DEF, rid, 5)?,
                    next(5)?,
                    md.rows[table::METHOD_DEF],
                )?,
            });
        }
        let mut methods = Vec::new();
        let mut fields = Vec::new();
        for t in &types {
            for rid in t.methods.clone() {
                let next = if rid == md.rows[table::METHOD_DEF] {
                    u32::MAX
                } else {
                    md.get(table::METHOD_DEF, rid + 1, 5)?
                };
                methods.push(MethodInfo {
                    rid,
                    owner: t.rid,
                    rva: md.get(table::METHOD_DEF, rid, 0)?,
                    impl_flags: md.get(table::METHOD_DEF, rid, 1)? as u16,
                    flags: md.get(table::METHOD_DEF, rid, 2)? as u16,
                    name: md.string(md.get(table::METHOD_DEF, rid, 3)?)?.to_owned(),
                    signature: md.get(table::METHOD_DEF, rid, 4)?,
                    params: run(
                        md.get(table::METHOD_DEF, rid, 5)?,
                        next,
                        md.rows[table::PARAM],
                    )?,
                });
            }
            for rid in t.fields.clone() {
                fields.push(FieldInfo {
                    rid,
                    owner: t.rid,
                    flags: md.get(table::FIELD, rid, 0)? as u16,
                    name: md.string(md.get(table::FIELD, rid, 1)?)?.to_owned(),
                    signature: md.get(table::FIELD, rid, 2)?,
                });
            }
        }
        let mut properties = Vec::new();
        let map_rows = md.rows[table::PROPERTY_MAP];
        for rid in 1..=map_rows {
            let owner = md.get(table::PROPERTY_MAP, rid, 0)?;
            let next = if rid == map_rows {
                u32::MAX
            } else {
                md.get(table::PROPERTY_MAP, rid + 1, 1)?
            };
            for prop in run(
                md.get(table::PROPERTY_MAP, rid, 1)?,
                next,
                md.rows[table::PROPERTY],
            )? {
                properties.push(PropertyInfo {
                    owner,
                    name: md.string(md.get(table::PROPERTY, prop, 1)?)?.to_owned(),
                    signature: md.get(table::PROPERTY, prop, 2)?,
                });
            }
        }
        let mut generics: HashMap<(usize, u32), Vec<String>> = HashMap::new();
        for rid in 1..=md.rows[table::GENERIC_PARAM] {
            let number = md.get(table::GENERIC_PARAM, rid, 0)? as usize;
            let owner = md.get(table::GENERIC_PARAM, rid, 2)?;
            let (owner_table, owner_rid) = if owner & 1 == 0 {
                (table::TYPE_DEF, owner >> 1)
            } else {
                (table::METHOD_DEF, owner >> 1)
            };
            let names = generics.entry((owner_table, owner_rid)).or_default();
            if number < 64 {
                if names.len() <= number {
                    names.resize(number + 1, String::new());
                }
                names[number] = md.string(md.get(table::GENERIC_PARAM, rid, 3)?)?.to_owned();
            }
        }
        Ok(Self {
            image,
            md,
            name,
            version,
            references,
            types,
            methods,
            fields,
            properties,
            generics,
        })
    }

    pub fn type_def(&self, rid: u32) -> Result<&TypeInfo> {
        self.types
            .get(rid.wrapping_sub(1) as usize)
            .ok_or_else(|| Malformed(format!("type {rid} does not exist")))
    }

    /// `Namespace.Outer.Inner` (`sep` between nested names: `.` for
    /// display, `+` for reflection names).
    pub fn type_def_name(&self, rid: u32, sep: char) -> Result<String> {
        let mut parts = Vec::new();
        let mut current = self.type_def(rid)?;
        for _ in 0..MAX_DEPTH {
            parts.push(current.name.clone());
            match current.enclosing {
                Some(outer) => current = self.type_def(outer)?,
                None => {
                    let mut name = String::new();
                    if !current.namespace.is_empty() {
                        name.push_str(&current.namespace);
                        name.push('.');
                    }
                    parts.reverse();
                    name.push_str(&parts.join(&sep.to_string()));
                    return Ok(name);
                }
            }
        }
        bad("types are nested too deeply")
    }

    fn type_ref_full(&self, rid: u32, depth: usize) -> Result<String> {
        if depth > MAX_DEPTH {
            return bad("type references are nested too deeply");
        }
        let scope = self.md.get(table::TYPE_REF, rid, 0)?;
        let name = self.md.string(self.md.get(table::TYPE_REF, rid, 1)?)?;
        let namespace = self.md.string(self.md.get(table::TYPE_REF, rid, 2)?)?;
        if let Some((table::TYPE_REF, outer)) = Metadata::decode(CodedKind::RESOLUTION_SCOPE, scope)
        {
            return Ok(format!("{}.{name}", self.type_ref_full(outer, depth + 1)?));
        }
        Ok(if namespace.is_empty() {
            name.to_owned()
        } else {
            format!("{namespace}.{name}")
        })
    }

    /// The name a `TypeDefOrRef` coded index names (a `TypeSpec` is
    /// rendered from its signature).
    pub fn type_ref_name(&self, coded: u32) -> Result<String> {
        self.type_token_name(coded_token(coded)?, 0)
    }

    /// The name of a type token (TypeDef, TypeRef or TypeSpec).
    pub fn type_token_name(&self, token: u32, depth: usize) -> Result<String> {
        let rid = token & 0x00FF_FFFF;
        if rid == 0 {
            return Ok(String::new());
        }
        match (token >> 24) as usize {
            table::TYPE_DEF => self.type_def_name(rid, '.'),
            table::TYPE_REF => self.type_ref_full(rid, depth),
            table::TYPE_SPEC => {
                if depth > MAX_DEPTH {
                    return bad("type specifications are nested too deeply");
                }
                let blob = self.md.blob(self.md.get(table::TYPE_SPEC, rid, 0)?)?;
                super::sig::type_name(self, &mut Reader::new(blob), &Context::default(), depth + 1)
            }
            other => bad(format!("token table {other:#x} is not a type")),
        }
    }

    pub fn generic_names(&self, table: usize, rid: u32) -> Option<&[String]> {
        self.generics.get(&(table, rid)).map(Vec::as_slice)
    }

    pub fn param_names(&self, method: &MethodInfo) -> Vec<(u16, String)> {
        method
            .params
            .clone()
            .filter_map(|rid| {
                let sequence = self.md.get(table::PARAM, rid, 1).ok()? as u16;
                let name = self
                    .md
                    .string(self.md.get(table::PARAM, rid, 2).ok()?)
                    .ok()?;
                Some((sequence, name.to_owned()))
            })
            .collect()
    }

    /// `Type::Member` for a method, field or member reference token.
    pub fn member_name(&self, token: u32) -> Result<String> {
        let rid = token & 0x00FF_FFFF;
        match (token >> 24) as usize {
            table::METHOD_DEF => {
                let m = self
                    .methods
                    .iter()
                    .find(|m| m.rid == rid)
                    .ok_or_else(|| Malformed(format!("method {rid} does not exist")))?;
                let sig = self.md.blob(m.signature)?;
                let ctx = Context {
                    type_def: Some(m.owner),
                    method: Some(m.rid),
                };
                let sig = super::sig::method_sig(self, sig, &ctx)?;
                Ok(format!(
                    "{}{} {}::{}({})",
                    if sig.has_this { "instance " } else { "" },
                    sig.ret,
                    self.type_def_name(m.owner, '.')?,
                    m.name,
                    sig.params.join(", ")
                ))
            }
            table::FIELD => {
                let f = self
                    .fields
                    .iter()
                    .find(|f| f.rid == rid)
                    .ok_or_else(|| Malformed(format!("field {rid} does not exist")))?;
                let ctx = Context {
                    type_def: Some(f.owner),
                    method: None,
                };
                let ty = super::sig::field_type(self, self.md.blob(f.signature)?, &ctx)?;
                Ok(format!(
                    "{ty} {}::{}",
                    self.type_def_name(f.owner, '.')?,
                    f.name
                ))
            }
            table::MEMBER_REF => {
                let class = self.md.get(table::MEMBER_REF, rid, 0)?;
                let name = self.md.string(self.md.get(table::MEMBER_REF, rid, 1)?)?;
                let blob = self.md.blob(self.md.get(table::MEMBER_REF, rid, 2)?)?;
                let owner = match Metadata::decode(CodedKind::MEMBER_REF_PARENT, class) {
                    Some((t @ (table::TYPE_DEF | table::TYPE_REF | table::TYPE_SPEC), r)) => {
                        self.type_token_name(((t as u32) << 24) | r, 0)?
                    }
                    Some((table::MODULE_REF, _)) => "<module>".into(),
                    Some((table::METHOD_DEF, r)) => {
                        return self.member_name((0x06 << 24) | r);
                    }
                    _ => return bad("a member reference has an unknown parent"),
                };
                let ctx = Context::default();
                if blob.first() == Some(&0x06) {
                    let ty = super::sig::field_type(self, blob, &ctx)?;
                    Ok(format!("{ty} {owner}::{name}"))
                } else {
                    let sig = super::sig::method_sig(self, blob, &ctx)?;
                    Ok(format!(
                        "{}{} {owner}::{name}({})",
                        if sig.has_this { "instance " } else { "" },
                        sig.ret,
                        sig.params.join(", ")
                    ))
                }
            }
            table::METHOD_SPEC => {
                let method = self.md.get(table::METHOD_SPEC, rid, 0)?;
                let (t, r) = Metadata::decode(CodedKind::METHOD_DEF_OR_REF, method)
                    .ok_or_else(|| Malformed("a method instantiation is invalid".into()))?;
                let blob = self.md.blob(self.md.get(table::METHOD_SPEC, rid, 1)?)?;
                let args = super::sig::instantiation(self, blob)?;
                Ok(format!(
                    "{}<{}>",
                    self.member_name(((t as u32) << 24) | r)?,
                    args.join(", ")
                ))
            }
            table::TYPE_DEF | table::TYPE_REF | table::TYPE_SPEC => self.type_token_name(token, 0),
            other => bad(format!("token table {other:#x} is not a member")),
        }
    }
}

/// The token a `TypeDefOrRef` coded index names.
pub fn coded_token(coded: u32) -> Result<u32> {
    match Metadata::decode(CodedKind::TYPE_DEF_OR_REF, coded) {
        Some((t, r)) => Ok(((t as u32) << 24) | r),
        None => bad("a type reference is invalid"),
    }
}

/// Where a signature is read: its type and method give generic names.
#[derive(Debug, Clone, Copy, Default)]
pub struct Context {
    pub type_def: Option<u32>,
    pub method: Option<u32>,
}
