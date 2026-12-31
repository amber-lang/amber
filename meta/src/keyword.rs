use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::{Attribute, DeriveInput, Error};

/// Generate the keyword traits and the registration of a syntax module
pub fn generate(input: &DeriveInput) -> TokenStream2 {
    let name = input.ident.clone();

    // Extract generics for proper impl generation
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

    let custom_keyword = match parse_keyword_attribute(&input.attrs) {
        Some(kw) => kw,
        None => {
            let err = Error::new(
                name.span(),
                "AutoKeyword requires #[keyword = \"...\"] attribute",
            );
            return err.into_compile_error();
        }
    };

    let keyword_str = custom_keyword;

    let custom_kind = parse_kind_attribute(&input.attrs);

    let ty = quote! { #name #ty_generics };
    let keyword_lit = quote! { #keyword_str };

    let kind_expression = match custom_kind {
        Some(kind_str) => {
            let kind_str_lower = kind_str.to_lowercase();
            match kind_str_lower.as_str() {
                "stmt" | "statement" => {
                    quote! { crate::modules::keywords::KeywordKind::Stmt }
                }
                "builtin_stmt" | "builtin-stmt" | "builtinstatement" => {
                    quote! { crate::modules::keywords::KeywordKind::BuiltinStmt }
                }
                "builtin_expr" | "builtin-expr" | "builtinexpr" => {
                    quote! { crate::modules::keywords::KeywordKind::BuiltinExpr }
                }
                "binary_op" | "binary-op" | "binaryop" => {
                    quote! { crate::modules::keywords::KeywordKind::BinaryOp }
                }
                _ => {
                    let err = Error::new(
                        name.span(),
                        format!(
                            "Invalid kind '{}'. Expected one of: stmt, builtin_stmt, builtin_expr, binary_op",
                            kind_str
                        )
                    );
                    return err.into_compile_error();
                }
            }
        }
        None => {
            quote! { crate::modules::keywords::KeywordKind::Stmt }
        }
    };

    let expanded = quote! {
        impl #impl_generics crate::modules::keywords::KeywordStmt for #ty #where_clause {
            fn keyword_stmt() -> &'static str {
                #keyword_lit
            }
        }

        impl #impl_generics crate::modules::keywords::KeywordExpr for #ty #where_clause {
            fn keyword_expr() -> &'static str {
                #keyword_lit
            }
        }

        impl #impl_generics crate::modules::keywords::BuiltinName for #ty #where_clause {
            fn builtin_name() -> &'static str {
                #keyword_lit
            }
        }

        // Register for auto-discovery via inventory
        inventory::submit! {
            crate::modules::keywords::KeywordRegistration::new_with_kind(
                stringify!(#name #ty_generics),
                #keyword_lit,
                #kind_expression,
            )
        }
    };

    expanded
}

/// Parse the `#[kind = "..."]` attribute
fn parse_kind_attribute(attrs: &[Attribute]) -> Option<String> {
    for attr in attrs {
        if attr.path().is_ident("kind") {
            let meta = &attr.meta;
            if let syn::Meta::NameValue(name_value) = meta {
                if let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(lit_str),
                    ..
                }) = &name_value.value
                {
                    return Some(lit_str.value());
                }
            }
        }
    }
    None
}

/// Parse the `#[keyword = "..."]` attribute
fn parse_keyword_attribute(attrs: &[Attribute]) -> Option<String> {
    for attr in attrs {
        if attr.path().is_ident("keyword") {
            // Parse the attribute value
            let meta = &attr.meta;
            if let syn::Meta::NameValue(name_value) = meta {
                if let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(lit_str),
                    ..
                }) = &name_value.value
                {
                    return Some(lit_str.value());
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::generate;
    use syn::{parse_quote, DeriveInput};

    #[test]
    fn every_kind_is_supported() {
        for (kind, expected) in [
            ("stmt", "Stmt"),
            ("statement", "Stmt"),
            ("builtin_stmt", "BuiltinStmt"),
            ("builtin_expr", "BuiltinExpr"),
            ("binary_op", "BinaryOp"),
        ] {
            let input: DeriveInput = parse_quote! {
                #[keyword = "example"]
                #[kind = #kind]
                struct Example;
            };
            let output = generate(&input).to_string();
            assert!(output.contains(&format!("KeywordKind :: {expected} ,")), "{kind} generated {output}");
            assert!(output.contains("\"example\""));
        }
    }

    #[test]
    fn statement_is_the_default_kind() {
        // Only a text is a valid kind
        let input: DeriveInput = parse_quote! {
            #[keyword = "example"]
            #[kind(binary_op)]
            struct Example;
        };
        assert!(generate(&input).to_string().contains("KeywordKind :: Stmt ,"));
    }

    #[test]
    fn unknown_kind_is_rejected() {
        let input: DeriveInput = parse_quote! {
            #[keyword = "example"]
            #[kind = "other"]
            struct Example;
        };
        assert!(generate(&input).to_string().contains("Invalid kind 'other'"));
    }

    #[test]
    fn keyword_is_required() {
        let message = "AutoKeyword requires";
        assert!(generate(&parse_quote! { struct Example; }).to_string().contains(message));
        assert!(generate(&parse_quote! { #[keyword = 1] struct Example; }).to_string().contains(message));
        assert!(generate(&parse_quote! { #[keyword(example)] struct Example; }).to_string().contains(message));
    }
}
