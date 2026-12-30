// Ported from graphify/ids.py:65-254 and graphify/export.py:149-155

use std::collections::{BTreeSet, HashMap, HashSet};

use sha1::{Digest, Sha1};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::{canonical_combining_class, is_combining_mark};

const MAX_FOLD_PASSES: usize = 6;

pub fn normalize_id(s: &str) -> String {
    let folded = if s.is_ascii() {
        s.to_ascii_lowercase()
    } else {
        fold_to_fixpoint(s)
    };
    let mut id = String::with_capacity(folded.len());
    for word in folded
        .split(|c| !is_word_char(c))
        .filter(|word| !word.is_empty())
    {
        if !id.is_empty() {
            id.push('_');
        }
        id.push_str(word);
    }
    id
}

pub fn make_id(parts: &[&str]) -> String {
    let trimmed: Vec<&str> = parts
        .iter()
        .filter(|part| !part.is_empty())
        .map(|part| part.trim_matches(['_', '.']))
        .collect();
    normalize_id(&trimmed.join("_"))
}

pub fn file_stem(rel_path: &str) -> String {
    let name_start = rel_path.rfind('/').map_or(0, |slash| slash + 1);
    match rel_path[name_start..].rfind('.') {
        Some(dot) if dot > 0 => rel_path[..name_start + dot].to_owned(),
        _ => rel_path.to_owned(),
    }
}

pub fn decl_salt(name: &str) -> String {
    sha1_prefix(name, 6)
}

pub fn short_salt(text: &str) -> String {
    sha1_prefix(text, 3)
}

fn sha1_prefix(text: &str, bytes: usize) -> String {
    Sha1::digest(text.as_bytes())
        .iter()
        .take(bytes)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn strip_diacritics_lower(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    let stripped: String = s
        .nfkd()
        .filter(|&c| canonical_combining_class(c) == 0)
        .collect();
    stripped.to_lowercase()
}

fn fold_to_fixpoint(s: &str) -> String {
    let mut current = s.to_owned();
    for _ in 0..MAX_FOLD_PASSES {
        let next: String = casefold(&current).nfkc().collect();
        if next == current {
            break;
        }
        current = next;
    }
    current
}

fn casefold(s: &str) -> String {
    let mut folded = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'ı' => folded.push(c),
            '\u{13A0}'..='\u{13FF}' | '\u{AB70}'..='\u{ABBF}' => folded.extend(c.to_uppercase()),
            _ => folded.extend(c.to_uppercase().flat_map(char::to_lowercase)),
        }
    }
    folded
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() && !is_combining_mark(c) && !('\u{1F150}'..='\u{1F189}').contains(&c)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeclKind {
    Type,
    Fn,
    Var,
    Ns,
    Alias,
}

impl DeclKind {
    pub const ALL: [Self; 5] = [Self::Type, Self::Fn, Self::Var, Self::Ns, Self::Alias];
}

type DeclKey = (DeclKind, String);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Owner {
    File,
    Decl(DeclKey),
}

#[derive(Debug, Default)]
pub struct DeclIdRegistry {
    assigned: HashMap<DeclKey, String>,
    owners: HashMap<String, Owner>,
    by_name: HashMap<DeclKey, BTreeSet<String>>,
    salted: HashSet<String>,
    spelled: HashMap<String, String>,
    respelled: HashMap<(DeclKind, String, String), String>,
}

impl DeclIdRegistry {
    pub fn new(reserved_ids: &[&str]) -> Self {
        let owners = reserved_ids
            .iter()
            .map(|&id| (id.to_owned(), Owner::File))
            .collect();
        Self {
            owners,
            ..Self::default()
        }
    }

    pub fn resolve(
        &mut self,
        nid: &str,
        name: &str,
        kind: DeclKind,
        taken: &HashSet<String>,
    ) -> String {
        let key = (kind, nid.to_owned());
        match self.owners.get(nid) {
            Some(Owner::Decl(owner)) if *owner == key => {
                return self.resolve_owned(key, name, taken);
            }
            None if !taken.contains(nid) => {
                self.owners.insert(nid.to_owned(), Owner::Decl(key.clone()));
                self.assigned.insert(key, nid.to_owned());
                self.record_spelling(nid, name, kind);
                return nid.to_owned();
            }
            _ => {}
        }
        if let Some(assigned) = self.assigned.get(&key) {
            return assigned.clone();
        }
        if taken.contains(nid) && self.is_duplicate_of_owner(nid, name, kind) {
            return nid.to_owned();
        }
        let candidate = self.salt(nid, name, kind, taken);
        self.owners
            .insert(candidate.clone(), Owner::Decl(key.clone()));
        self.assigned.insert(key, candidate.clone());
        candidate
    }

    pub fn lookup(&self, name: &str, kinds: &[DeclKind]) -> Option<&str> {
        let norm = normalize_id(name);
        let groups: Vec<&BTreeSet<String>> = kinds
            .iter()
            .filter_map(|&kind| self.by_name.get(&(kind, norm.clone())))
            .collect();
        let exact: BTreeSet<&String> = groups
            .iter()
            .flat_map(|ids| ids.iter())
            .filter(|id| {
                self.spelled
                    .get(*id)
                    .is_some_and(|spelling| spelling == name)
            })
            .collect();
        if exact.len() == 1 {
            return exact.first().map(|id| id.as_str());
        }
        let ids = groups.first()?;
        if ids.len() == 1 {
            ids.first().map(String::as_str)
        } else {
            None
        }
    }

    fn resolve_owned(&mut self, key: DeclKey, name: &str, taken: &HashSet<String>) -> String {
        let (kind, nid) = &key;
        let first = self.spelled.get(nid).map_or(name, String::as_str);
        if name == first || name.trim_matches('_') != first.trim_matches('_') {
            return self.assigned.get(&key).unwrap_or(nid).clone();
        }
        let respelling = (*kind, nid.clone(), name.to_owned());
        if let Some(respelled) = self.respelled.get(&respelling) {
            return respelled.clone();
        }
        let candidate = self.salt(nid, name, *kind, taken);
        let candidate_key = (*kind, candidate.clone());
        self.owners
            .insert(candidate.clone(), Owner::Decl(candidate_key.clone()));
        self.assigned.insert(candidate_key, candidate.clone());
        self.respelled.insert(respelling, candidate.clone());
        candidate
    }

    fn is_duplicate_of_owner(&self, nid: &str, name: &str, kind: DeclKind) -> bool {
        let Some(Owner::Decl((owner_kind, _))) = self.owners.get(nid) else {
            return false;
        };
        let same_spelling = self
            .spelled
            .get(nid)
            .is_some_and(|spelling| spelling == name);
        !self.salted.contains(nid) && (*owner_kind == kind || same_spelling)
    }

    fn salt(&mut self, nid: &str, name: &str, kind: DeclKind, taken: &HashSet<String>) -> String {
        let base = make_id(&[nid, &decl_salt(name)]);
        let mut candidate = base.clone();
        let mut counter = 2_u32;
        while taken.contains(&candidate) || self.owners.contains_key(&candidate) {
            candidate = make_id(&[&base, &counter.to_string()]);
            counter += 1;
        }
        self.salted.insert(candidate.clone());
        self.record_spelling(&candidate, name, kind);
        candidate
    }

    fn record_spelling(&mut self, id: &str, name: &str, kind: DeclKind) {
        self.spelled.insert(id.to_owned(), name.to_owned());
        self.by_name
            .entry((kind, normalize_id(name)))
            .or_default()
            .insert(id.to_owned());
    }
}
