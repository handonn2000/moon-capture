//! The licences of all libraries in the app, which have to come with it.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    env,
    fmt::Write as _,
    fs,
    path::Path,
    process::Command,
};

use serde::Deserialize;

use crate::Result;

/// What `cargo metadata` knows.
#[derive(Debug, Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_members: BTreeSet<String>,
    resolve: Resolve,
}

#[derive(Debug, Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    license: Option<String>,
    repository: Option<String>,
    manifest_path: String,
}

#[derive(Debug, Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Debug, Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dependency>,
}

#[derive(Debug, Deserialize)]
struct Dependency {
    pkg: String,
    dep_kinds: Vec<Kind>,
}

/// `None` stands for a library that becomes a part of the program.
#[derive(Debug, Deserialize)]
struct Kind {
    kind: Option<String>,
}

/// One text with everything that the libraries of these programs ask for.
pub(crate) fn collect(programs: &[&str]) -> Result<String> {
    let output = Command::new(env!("CARGO"))
        .current_dir(crate::source(""))
        .args(["metadata", "--format-version", "1", "--locked"])
        .args(["--filter-platform", "aarch64-apple-darwin"])
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into());
    }
    let metadata: Metadata = serde_json::from_slice(&output.stdout)?;
    let mut list = String::from("MoonCapture contains these libraries.\n\n");
    // Many libraries have the same text, so each is written once.
    let mut texts = BTreeMap::<String, Vec<String>>::new();
    for package in linked(&metadata, programs) {
        let Package { name, version, license, repository, .. } = package;
        let license = license.as_deref().unwrap_or("see below");
        let repository = repository.as_deref().unwrap_or_default();
        writeln!(list, "{name} {version}: {license} {repository}")?;
        let folder = Path::new(&package.manifest_path).parent().unwrap_or(Path::new(""));
        for text in license_files(folder)? {
            texts.entry(text).or_default().push(format!("{name} {version}"));
        }
    }
    for (text, names) in texts {
        write!(list, "\n{}\n{}\n\n{}\n", "=".repeat(80), names.join(", "), text.trim())?;
    }
    Ok(list)
}

/// The libraries that end up in these programs, without our own.
fn linked<'a>(metadata: &'a Metadata, programs: &[&str]) -> Vec<&'a Package> {
    let nodes: HashMap<_, _> = metadata.resolve.nodes.iter().map(|n| (&n.id, &n.deps)).collect();
    let mut open: Vec<_> = metadata
        .packages
        .iter()
        .filter(|package| programs.contains(&package.name.as_str()))
        .map(|package| &package.id)
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(id) = open.pop() {
        if seen.insert(id) {
            let deps = nodes.get(id).into_iter().copied().flatten();
            let linked = deps.filter(|dep| dep.dep_kinds.iter().any(|kind| kind.kind.is_none()));
            open.extend(linked.map(|dep| &dep.pkg));
        }
    }
    let mut packages: Vec<_> = metadata
        .packages
        .iter()
        .filter(|package| {
            !metadata.workspace_members.contains(&package.id) && seen.contains(&package.id)
        })
        .collect();
    packages.sort_by_key(|package| (&package.name, &package.version));
    packages
}

/// The texts next to a library.
fn license_files(folder: &Path) -> Result<BTreeSet<String>> {
    let mut texts = BTreeSet::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let is_license = ["license", "licence", "copying", "notice", "copyright", "third-party"]
            .iter()
            .any(|start| name.starts_with(start) || name.starts_with(&format!("un{start}")));
        if is_license && entry.file_type()?.is_file() {
            texts.insert(String::from_utf8_lossy(&fs::read(entry.path())?).into_owned());
        }
    }
    Ok(texts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_library_has_its_license() {
        let text = collect(&["mooncapture", "mooncapture-transcriber"]).expect("cargo works");
        for part in
            ["objc2-app-kit ", "transcribe-cpp-sys ", "tinyasr ", "Permission is hereby granted"]
        {
            assert!(text.contains(part), "{part}");
        }
        assert!(!text.contains("proptest "), "libraries of tests are not in the app");
    }
}
