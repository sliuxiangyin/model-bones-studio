use anyhow::{Result, ensure};
use proc_macro2::{Span, TokenStream, TokenTree};
use quote::ToTokens;
use serde::{Deserialize, Serialize};
use syn::{
    spanned::Spanned,
    visit::{self, Visit},
};

#[derive(Deserialize, Serialize, Debug)]
pub struct Symbol {
    pub name: String,
    pub kind: String,
    pub start: usize,
    pub end: usize,
    pub signature: String,
}
#[derive(Default)]
struct Collector {
    scope: Vec<String>,
    items: Vec<Symbol>,
}
impl Collector {
    fn add(&mut self, name: &str, kind: &str, first: Span, last: Span, signature: String) {
        let mut path = self.scope.clone();
        path.push(name.into());
        self.items.push(Symbol {
            name: path.join("::"),
            kind: kind.into(),
            start: first.start().line,
            end: last.end().line,
            signature,
        });
    }
    fn function(&mut self, sig: &syn::Signature, span: Span) {
        self.add(
            &sig.ident.to_string(),
            "fn",
            span,
            span,
            sig.to_token_stream().to_string(),
        );
    }
}
macro_rules! named_items {
 ($($method:ident $ty:ident $kind:literal),*)=>{$(
 fn $method(&mut self,n:&'ast syn::$ty){self.add(&n.ident.to_string(),$kind,n.span(),n.span(),String::new()); self.scope.push(n.ident.to_string());visit::$method(self,n);self.scope.pop();}
 )*}
}
impl<'ast> Visit<'ast> for Collector {
    named_items!(visit_item_mod ItemMod "mod",visit_item_struct ItemStruct "struct",visit_item_enum ItemEnum "enum",visit_item_trait ItemTrait "trait",visit_item_type ItemType "type");
    fn visit_item_impl(&mut self, n: &'ast syn::ItemImpl) {
        let ty = n.self_ty.to_token_stream().to_string().replace(' ', "");
        let owner = match &n.trait_ {
            Some((_, tr, _)) => format!(
                "<{} as {}>",
                ty,
                tr.to_token_stream().to_string().replace(' ', "")
            ),
            None => ty,
        };
        self.scope.push(owner);
        visit::visit_item_impl(self, n);
        self.scope.pop();
    }
    fn visit_item_fn(&mut self, n: &'ast syn::ItemFn) {
        self.function(&n.sig, n.span());
        self.scope.push(n.sig.ident.to_string());
        visit::visit_item_fn(self, n);
        self.scope.pop();
    }
    fn visit_impl_item_fn(&mut self, n: &'ast syn::ImplItemFn) {
        self.function(&n.sig, n.span());
        self.scope.push(n.sig.ident.to_string());
        visit::visit_impl_item_fn(self, n);
        self.scope.pop();
    }
    fn visit_trait_item_fn(&mut self, n: &'ast syn::TraitItemFn) {
        self.function(&n.sig, n.span());
        self.scope.push(n.sig.ident.to_string());
        visit::visit_trait_item_fn(self, n);
        self.scope.pop();
    }
    fn visit_foreign_item_fn(&mut self, n: &'ast syn::ForeignItemFn) {
        self.function(&n.sig, n.span());
    }
}

pub fn parse(path: &str, src: &str) -> Result<Vec<Symbol>> {
    let mut c = Collector::default();
    if path.ends_with(".rs") {
        c.visit_file(&syn::parse_file(src)?);
    } else {
        // Only lexical grouping is needed for WGSL. Groups hide comments and nested braces.
        let tokens: TokenStream = src
            .parse()
            .map_err(|e| anyhow::anyhow!("WGSL tokenization: {e}"))?;
        let mut it = tokens.into_iter();
        while let Some(token) = it.next() {
            let TokenTree::Ident(keyword) = token else {
                continue;
            };
            if keyword != "fn" && keyword != "struct" {
                continue;
            }
            let Some(TokenTree::Ident(name)) = it.next() else {
                anyhow::bail!("expected WGSL name")
            };
            let mut signature = format!("{keyword} {name}");
            let mut found = false;
            for t in it.by_ref() {
                if let TokenTree::Group(g) = &t
                    && g.delimiter() == proc_macro2::Delimiter::Brace
                {
                    c.add(
                        &name.to_string(),
                        &keyword.to_string(),
                        keyword.span(),
                        g.span(),
                        signature,
                    );
                    found = true;
                    break;
                }
                signature.push_str(&t.to_string());
            }
            ensure!(found, "missing WGSL body for {name}");
        }
    }
    Ok(c.items)
}
