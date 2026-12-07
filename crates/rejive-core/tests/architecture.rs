//! The workspace's dependency rules (spec §2.1 and §9.1), checked against the
//! resolved dependency graph so the architecture can't drift unnoticed.

use std::collections::{BTreeSet, HashMap};

use cargo_metadata::{DependencyKind, Metadata, MetadataCommand, Package, PackageId};

/// Crates that touch a device, the disk, the OS or the UI. None may reach `rejive-core`.
const IO_CRATES: &[&str] = &[
    "rune",
    "rune-kit",
    "symphonia",
    "cpal",
    "rubato",
    "coreaudio-rs",
    "lofty",
    "rusqlite",
    "souvlaki",
];

const WORKSPACE_CRATES: &[&str] = &[
    "rejive",
    "rejive-core",
    "rejive-audio",
    "rejive-library",
    "rejive-media",
];

struct Graph {
    metadata: Metadata,
    normal_deps: HashMap<PackageId, Vec<PackageId>>,
}

impl Graph {
    fn load() -> Self {
        let metadata = MetadataCommand::new()
            .manifest_path(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml"))
            .exec()
            .expect("cargo metadata runs");
        let resolve = metadata.resolve.as_ref().expect("a resolved graph");
        let normal_deps = resolve
            .nodes
            .iter()
            .map(|node| {
                let deps = node
                    .deps
                    .iter()
                    .filter(|dep| {
                        dep.dep_kinds
                            .iter()
                            .any(|k| k.kind == DependencyKind::Normal)
                    })
                    .map(|dep| dep.pkg.clone())
                    .collect();
                (node.id.clone(), deps)
            })
            .collect();
        Graph {
            metadata,
            normal_deps,
        }
    }

    fn package(&self, name: &str) -> &Package {
        self.metadata
            .packages
            .iter()
            .find(|p| p.name.as_str() == name)
            .unwrap_or_else(|| panic!("crate `{name}` is in the dependency graph"))
    }

    /// Names of every crate `name` reaches through normal (non-dev, non-build) dependencies.
    fn reaches(&self, name: &str) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![self.package(name).id.clone()];
        let mut names = BTreeSet::new();
        while let Some(id) = stack.pop() {
            for dep in self.normal_deps.get(&id).into_iter().flatten() {
                if seen.insert(dep.clone()) {
                    names.insert(self.metadata[dep].name.to_string());
                    stack.push(dep.clone());
                }
            }
        }
        names
    }
}

#[test]
fn rejive_core_reaches_no_workspace_crate_and_no_io_crate() {
    let graph = Graph::load();
    let reached = graph.reaches("rejive-core");
    let bad: Vec<_> = IO_CRATES
        .iter()
        .chain(WORKSPACE_CRATES)
        .filter(|c| reached.contains(**c))
        .collect();
    assert!(
        bad.is_empty(),
        "rejive-core must stay plain Rust, but reaches {bad:?}"
    );
}

#[test]
fn only_the_rejive_binary_depends_on_rune() {
    let graph = Graph::load();
    assert!(
        graph.reaches("rejive").contains("rune"),
        "the rejive binary draws the UI with Rune"
    );
    for name in WORKSPACE_CRATES.iter().filter(|n| **n != "rejive") {
        assert!(
            !graph.reaches(name).contains("rune"),
            "{name} must not depend on Rune; only the rejive binary may"
        );
    }
}

#[test]
fn rune_pulls_in_no_audio_or_media_stack() {
    let graph = Graph::load();
    let reached = graph.reaches("rune");
    for banned in ["symphonia", "cpal", "rodio", "souvlaki"] {
        assert!(
            !reached.contains(banned),
            "Rune's audio and media features must stay off, but Rune reaches {banned}"
        );
    }
}
