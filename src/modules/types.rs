use std::fmt::Display;

use crate::utils::ParserMetadata;
use heraclitus_compiler::prelude::*;
use itertools::Itertools;

// TODO (performance): Types are cloned very often (~80k clones while compiling a single
// stdlib test script). `Type` is 24 bytes and ~91% of clones are unit variants that don't
// allocate, but every `Array` and `Union` clone heap-allocates. Consider interning types
// (a small `Copy` handle into a type table) if profiling shows a measurable benefit.
// Fix the excessive re-typechecking in the warm-up pass first, as it causes most of the clones.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum Type {
    #[default]
    Null,
    Text,
    Bool,
    Num,
    Int,
    Array(Box<Type>),
    Union(Vec<Type>),
    Generic,
}

impl Type {
    #[inline]
    pub fn array_of(kind: Type) -> Self {
        Self::Array(Box::new(kind))
    }

    pub fn is_subset_of(&self, other: &Type) -> bool {
        match (self, other) {
            (Type::Generic, Type::Generic) => false,
            (_, Type::Generic) => true,
            (Type::Int, Type::Num) => true,
            (Type::Array(current), Type::Array(other)) => match (&**current, &**other) {
                (current, Type::Generic) if *current != Type::Generic => true,
                (Type::Int, Type::Num) => true,
                (a, b) => a.is_subset_of(b),
            },
            (Type::Union(types), other) => types.iter().all(|t| t.is_allowed_in(other)),
            (other, Type::Union(types)) => types.iter().any(|t| other.is_allowed_in(t)),
            _ => false,
        }
    }

    pub fn is_subseteq_of(&self, other: &Type) -> bool {
        self == other || self.is_subset_of(other)
    }

    /// Excludes a type from the current type
    pub fn exclude(&self, other: &Type) -> Option<Type> {
        match self {
            Type::Union(types) => {
                let mut new_types = Vec::new();
                // Iterate over all types and exclude the type from the union
                for t in types {
                    if let Some(remaining) = t.exclude(other) {
                        new_types.push(remaining);
                    }
                }
                if new_types.is_empty() {
                    None
                } else if new_types.len() == 1 {
                    Some(new_types[0].clone())
                } else {
                    Some(Type::Union(new_types))
                }
            }
            t => {
                if t.is_subseteq_of(other) {
                    None
                } else {
                    Some(t.clone())
                }
            }
        }
    }

    pub fn is_allowed_in(&self, other: &Type) -> bool {
        if self == &Type::Generic || self.is_subseteq_of(other) {
            return true;
        }

        if let (Type::Array(const_type), Type::Array(other_type)) = (self, other) {
            return const_type.is_allowed_in(other_type);
        }

        false
    }

    /// Resolve empty arrays against their peers without promoting different
    /// concrete element types (e.g. Int and Num) in a literal.
    pub fn infer_array_type(&self, other: &Type) -> Option<Type> {
        match (self, other) {
            (Type::Array(a), Type::Array(b)) => {
                let element = match (&**a, &**b) {
                    (Type::Generic, t) | (t, Type::Generic) => t.clone(),
                    (a, b) if a == b => a.clone(),
                    (a, b) => a.infer_array_type(b)?,
                };
                Some(Type::array_of(element))
            }
            _ => None,
        }
    }

    /// Nested arrays use one heap ID at the shell ABI boundary.
    pub fn is_handle(&self) -> bool {
        matches!(self, Type::Array(inner) if inner.is_array())
    }

    pub fn is_native_array(&self) -> bool {
        self.is_array() && !self.is_handle()
    }

    pub fn is_array(&self) -> bool {
        matches!(self, Type::Array(_))
    }

    pub fn is_strictly_typed(&self) -> bool {
        match self {
            Type::Generic => false,
            Type::Union(_) => false,
            Type::Array(inner) => inner.is_strictly_typed(),
            _ => true,
        }
    }

    /// Returns true if this type is or contains an unresolved generic type.
    pub fn has_generic(&self) -> bool {
        match self {
            Type::Generic => true,
            Type::Array(inner) => inner.has_generic(),
            Type::Union(types) => types.iter().any(Type::has_generic),
            _ => false,
        }
    }

    // Checks if two types can possibly intersect
    pub fn can_intersect(&self, other: &Type) -> bool {
        match (self, other) {
            (a, b) if a == b => true,
            (Type::Int, Type::Num) | (Type::Num, Type::Int) => true,
            // Union types
            (Type::Union(types), target) => types.iter().any(|t| t.can_intersect(target)),
            (target, Type::Union(types)) => types.iter().any(|t| target.can_intersect(t)),
            // Array types
            (Type::Array(inner_a), Type::Array(inner_b)) => inner_a.can_intersect(inner_b),
            // Generic can be anything
            (Type::Generic, _) | (_, Type::Generic) => true,
            // Different primitive types never intersect
            _ => false,
        }
    }
}

impl Display for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Type::Text => write!(f, "Text"),
            Type::Bool => write!(f, "Bool"),
            Type::Num => write!(f, "Num"),
            Type::Int => write!(f, "Int"),
            Type::Null => write!(f, "Null"),
            Type::Array(t) => {
                if **t == Type::Generic {
                    write!(f, "[]")
                } else {
                    write!(f, "[{t}]")
                }
            }
            Type::Union(types) => write!(f, "{}", types.iter().map(|t| t.to_string()).join(" | ")),
            Type::Generic => write!(f, "Generic"),
        }
    }
}

pub trait Typed {
    fn get_type(&self) -> Type;
}

// Tries to parse the type - if it fails, it fails loudly
pub fn parse_type(meta: &mut ParserMetadata) -> Result<Type, Failure> {
    let tok = meta.get_current_token();
    try_parse_type(meta).map_err(|_| {
        Failure::Loud(Message::new_err_at_token(meta, tok).message("Expected a data type"))
    })
}

// Tries to parse the type - if it fails, it fails quietly
pub fn try_parse_type(meta: &mut ParserMetadata) -> Result<Type, Failure> {
    let mut left = try_parse_simple_type(meta)?;
    // Parse union type
    while token(meta, "|").is_ok() {
        let right = try_parse_simple_type(meta)?;
        left = match (left, right) {
            (Type::Union(mut left_types), Type::Union(mut right_types)) => {
                left_types.append(&mut right_types);
                Type::Union(left_types)
            }
            (Type::Union(mut left_types), right) => {
                left_types.push(right);
                Type::Union(left_types)
            }
            (left, Type::Union(mut right_types)) => {
                let mut left_types = vec![left];
                left_types.append(&mut right_types);
                Type::Union(left_types)
            }
            (left, right) => Type::Union(vec![left, right]),
        }
    }

    Ok(left)
}

fn try_parse_simple_type(meta: &mut ParserMetadata) -> Result<Type, Failure> {
    let tok = meta.get_current_token();
    let res = match tok.clone() {
        Some(matched_token) => {
            match matched_token.word.as_ref() {
                "Text" => {
                    meta.increment_index();
                    Ok(Type::Text)
                }
                "Bool" => {
                    meta.increment_index();
                    Ok(Type::Bool)
                }
                "Num" => {
                    meta.increment_index();
                    Ok(Type::Num)
                }
                "Int" => {
                    meta.increment_index();
                    Ok(Type::Int)
                }
                "Null" => {
                    meta.increment_index();
                    Ok(Type::Null)
                }
                "[" => {
                    let index = meta.get_index();
                    meta.increment_index();
                    if token(meta, "]").is_ok() {
                        Ok(Type::Array(Box::new(Type::Generic)))
                    } else {
                        match try_parse_type(meta) {
                            Ok(Type::Union(_)) => {
                                error!(meta, tok, "Arrays don't support mixed type values")
                            }
                            Ok(result_type) => {
                                token(meta, "]")?;
                                Ok(Type::Array(Box::new(result_type)))
                            }
                            Err(_) => {
                                meta.set_index(index);
                                Err(Failure::Quiet(PositionInfo::at_eof(meta)))
                            }
                        }
                    }
                }
                // Error messages to help users of other languages understand the syntax
                text @ ("String" | "Char") => {
                    error!(
                        meta,
                        tok,
                        format!("'{text}' is not a valid data type. Did you mean 'Text'?")
                    )
                }
                number @ ("Number" | "Float" | "Double") => {
                    error!(
                        meta,
                        tok,
                        format!("'{number}' is not a valid data type. Did you mean 'Num'?")
                    )
                }
                "Boolean" => {
                    error!(
                        meta,
                        tok, "'Boolean' is not a valid data type. Did you mean 'Bool'?"
                    )
                }
                array @ ("List" | "Array") => {
                    error!(meta, tok => {
                        message: format!("'{array}'<T> is not a valid data type. Did you mean '[T]'?"),
                        comment: "Where 'T' is the type of the array elements"
                    })
                }
                // The quiet error
                _ => Err(Failure::Quiet(PositionInfo::at_eof(meta))),
            }
        }
        None => Err(Failure::Quiet(PositionInfo::at_eof(meta))),
    };

    res
}

#[cfg(test)]
mod tests {
    use super::Type;

    #[test]
    fn concrete_array_is_a_subset_of_generic_array() {
        let a = Type::Array(Box::new(Type::Text));
        let b = Type::Array(Box::new(Type::Generic));

        assert!(a.is_subset_of(&b));
    }

    #[test]
    fn generic_array_is_not_a_subset_of_concrete_array() {
        let a = Type::Array(Box::new(Type::Text));
        let b = Type::Array(Box::new(Type::Generic));

        assert!(!b.is_subset_of(&a));
        assert!(b.is_allowed_in(&a));
    }

    #[test]
    fn concrete_array_is_not_a_subset_of_itself() {
        let a = Type::Array(Box::new(Type::Text));

        assert!(!a.is_subset_of(&a));
    }

    #[test]
    fn generic_array_is_not_a_subset_of_itself() {
        let a = Type::Array(Box::new(Type::Generic));

        assert!(!a.is_subset_of(&a));
    }
}
