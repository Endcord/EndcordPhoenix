//! Locators as data: a manifest names each thing the loader needs and the shape of code that finds it. A locator that
//! doesn't resolve to exactly one function fails; several matches is a failure, not a guess. The loader refuses a build
//! where any locator fails rather than hooking the wrong function.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::StrRef;
use crate::pe::{Function, Image};
use crate::xref::XrefIndex;

/// One manifest per build family, kept as JSON next to the loader.
#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub locators: Vec<Locator>,
}

/// A name and the constraints that find it. Every constraint given must hold; the result is the functions that satisfy
/// all of them. A locator with no constraints is an error, so a typo can't silently match nothing.
#[derive(Debug, Clone, Deserialize)]
pub struct Locator {
    pub name: String,
    /// Rust `&str` literals the function loads, matched with their length
    #[serde(default)]
    pub uses_str: Vec<String>,
    /// NUL-free byte runs in read-only data the function references, length not checked
    #[serde(default)]
    pub uses_string: Vec<String>,
    /// a source path that one of the function's panic locations ends with
    #[serde(default)]
    pub in_file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Exactly one function: what a locator is for
    Found(Function),
    /// No constraints given
    Empty,
    /// Nothing matched all constraints
    None,
    /// Several matched: the locator needs narrowing
    Many(Vec<Function>),
}

impl Outcome {
    pub fn found(&self) -> Option<Function> {
        match self {
            Outcome::Found(function) => Some(*function),
            _ => None,
        }
    }
}

/// A locator's name paired with what it resolved to
#[derive(Debug, Clone)]
pub struct Resolved<'a> {
    pub name: &'a str,
    pub outcome: Outcome,
}

impl Manifest {
    pub fn parse(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }

    /// Resolves every locator. The `&str` table is passed in because one pass builds it and several locators reuse it.
    pub fn resolve<'a>(&'a self, image: &Image<'_>, index: &XrefIndex, table: &[StrRef]) -> Vec<Resolved<'a>> {
        self.locators.iter().map(|locator| Resolved { name: &locator.name, outcome: locator.resolve(image, index, table) }).collect()
    }

    /// Resolves against a freshly built index and `&str` table. For a one-off; the loader keeps the index to reuse it.
    pub fn resolve_image<'a>(&'a self, image: &Image<'_>) -> Vec<Resolved<'a>> {
        let index = XrefIndex::build(image);
        let table = image.str_table();
        self.resolve(image, &index, &table)
    }
}

impl Locator {
    fn resolve(&self, image: &Image<'_>, index: &XrefIndex, table: &[StrRef]) -> Outcome {
        let mut sets: Vec<BTreeSet<Function>> = Vec::new();
        for text in &self.uses_str {
            sets.push(index.functions_using_str(image, text).into_iter().collect());
        }
        for text in &self.uses_string {
            sets.push(index.functions_using_string(image, text).into_iter().collect());
        }
        if let Some(suffix) = &self.in_file {
            sets.push(index.functions_in_file(image, table, suffix).into_iter().collect());
        }
        let Some((first, rest)) = sets.split_first() else {
            return Outcome::Empty;
        };
        let hits: Vec<Function> = first.iter().filter(|function| rest.iter().all(|set| set.contains(function))).copied().collect();
        match hits.as_slice() {
            [] => Outcome::None,
            [only] => Outcome::Found(*only),
            _ => Outcome::Many(hits),
        }
    }
}

/// The resolved functions by name, or the names that didn't resolve to exactly one. The gate the loader uses: all or
/// nothing.
pub fn resolve_all<'a>(manifest: &'a Manifest, image: &Image<'_>, index: &XrefIndex, table: &[StrRef]) -> Result<Vec<(&'a str, Function)>, Vec<&'a str>> {
    let resolved = manifest.resolve(image, index, table);
    let failed: Vec<&str> = resolved.iter().filter(|entry| entry.outcome.found().is_none()).map(|entry| entry.name).collect();
    if failed.is_empty() {
        Ok(resolved.into_iter().filter_map(|entry| entry.outcome.found().map(|function| (entry.name, function))).collect())
    } else {
        Err(failed)
    }
}
