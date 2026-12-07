//! Installing a mod from a package archive.
//!
//! The archive is a `.zip` holding the mod's `manifest.json`, its entry
//! (`mod.wasm`) and whatever else it ships. It is unpacked into a scratch
//! folder **next to** the mods directory, validated with the same [`load`] the
//! app uses at startup, and only then moved into place as `<manifest id>/`.
//!
//! Two properties matter and are the reason this lives here rather than in a
//! shell one-liner:
//!
//! - **Nothing from an archive is written outside the package folder.** Every
//!   entry path is resolved with the zip crate's `enclosed_name`, which refuses
//!   `..` and only ever yields components that stay inside the target (an
//!   absolute or drive-prefixed name is normalised into the package), so a
//!   crafted archive cannot drop files elsewhere ("zip slip").
//! - **A bad package never breaks a working install.** The new copy is fully
//!   extracted and validated before the old one is touched; a replacement moves
//!   the old copy aside and puts it back if the new one cannot be moved in.
//!   A hard kill *between* those two renames leaves the only copy under
//!   `.old-…` — nothing here can close that window without
//!   `renameat2(RENAME_EXCHANGE)`.

use anyhow::{Context, Result, bail};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use super::capability::Requested;
use super::{load, sanitize_log};

/// Untrusted packages are bounded: a mod is a handful of files, and a "zip
/// bomb" must not be able to fill the disk from one `slaq mods install`.
const MAX_ENTRIES: usize = 4_000;
const MAX_UNCOMPRESSED: u64 = 64 * 1024 * 1024;

/// The largest archive `slaq mods install` will download.
pub const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;

/// An archive that has been installed.
pub struct Installed {
    /// The manifest id: the name of the folder it now lives in.
    pub id: String,
    /// The manifest's display name, for the confirmation line.
    pub name: String,
    /// The manifest version.
    pub version: String,
    /// Where it lives.
    pub dir: PathBuf,
    /// What its manifest asks for (what `--grant` would grant).
    pub requested: Requested,
}

/// Unpacks `zip_bytes` and installs it under `mods_dir`.
///
/// The package is validated before the existing copy (if any) is touched, and a
/// replacement moves the old copy aside instead of deleting it first: a failure
/// at any step leaves a working install. `force` replaces an installed mod that
/// has the same id.
pub fn from_zip(zip_bytes: &[u8], mods_dir: &Path, force: bool) -> Result<Installed> {
    std::fs::create_dir_all(mods_dir)
        .with_context(|| format!("cannot create {}", mods_dir.display()))?;
    // The scratch folder is a **sibling** of the mods directory, never inside
    // it: the scanners walk the mods dir for `manifest.json`, so a crash
    // leftover here would be picked up as a mod (and, sorting first, shadow the
    // real one). A sibling is also the same filesystem, so `rename` stays cheap.
    let parent = mods_dir.parent().unwrap_or(mods_dir);
    let scratch = parent.join(format!(".install-{}-{}", std::process::id(), nonce()));
    std::fs::create_dir(&scratch)
        .with_context(|| format!("cannot create {}", scratch.display()))?;
    let mut guard = Scratch {
        dir: scratch.clone(),
        keep: false,
    };

    extract(zip_bytes, &scratch)?;
    // A package may put its files at the archive root (what the published ones
    // do) or inside a single top-level folder (a zip of a folder): accept both.
    let package = package_root(&scratch);
    let loaded = load(&package).context("the archive is not a valid mod package")?;
    // The host refuses a component over 8 MiB when it loads it; refuse it here,
    // where the message can say why, rather than accept a mod that never
    // appears (and record a consent decision for it).
    if let Ok(meta) = std::fs::metadata(&loaded.wasm)
        && meta.len() > super::MAX_COMPONENT_BYTES as u64
    {
        bail!(
            "the component is larger than {} MiB",
            super::MAX_COMPONENT_BYTES / (1024 * 1024)
        );
    }
    let id = loaded.manifest.id.clone();
    let dest = mods_dir.join(&id);
    // Another folder may already declare this id (a hand-unpacked copy, say).
    // The loader takes the first one by name, so writing `mods/<id>` would
    // silently lose to it: refuse instead of installing a second copy.
    if let Ok(entries) = std::fs::read_dir(mods_dir) {
        for entry in entries.flatten() {
            let dir = entry.path();
            if dir == dest || !dir.join("manifest.json").is_file() {
                continue;
            }
            if let Ok(other) = load(&dir)
                && other.manifest.id == id
            {
                bail!(
                    "mod {} is already installed at {} (remove that folder and retry)",
                    sanitize_log(&id),
                    dir.display()
                );
            }
        }
    }

    if dest.exists() && !force {
        bail!(
            "mod {} is already installed at {} (use --force to replace it)",
            sanitize_log(&id),
            dest.display()
        );
    }
    // Move the old copy aside (not delete it), move the new one in, then drop
    // the old one. If the second rename fails the first is undone: there is no
    // step at which the working install is gone.
    let old = if dest.exists() {
        let old = parent.join(format!(".old-{}-{}", std::process::id(), nonce()));
        std::fs::rename(&dest, &old)
            .with_context(|| format!("cannot move the old {} aside", dest.display()))?;
        Some(old)
    } else {
        None
    };
    if let Err(e) = std::fs::rename(&package, &dest) {
        if let Some(old) = &old
            && let Err(back) = std::fs::rename(old, &dest)
        {
            // Do not hide it: the mod is now missing, and its only copy is here.
            eprintln!(
                "could not restore {} (its previous copy is at {}): {back:#}",
                dest.display(),
                old.display()
            );
        }
        return Err(e).with_context(|| {
            format!(
                "cannot move the package into {} (the mods directory and its \
                 parent must be on the same filesystem)",
                dest.display()
            )
        });
    }
    // When the package was the scratch folder itself, it is now the install:
    // the guard must not delete it.
    guard.keep = package == scratch;
    drop(guard);
    if let Some(old) = old {
        // A failure here only leaves an inert `.old-…` sibling behind.
        let _ = std::fs::remove_dir_all(&old);
    }

    Ok(Installed {
        id,
        name: loaded.manifest.name,
        version: loaded.manifest.version,
        dir: dest,
        requested: loaded.requested,
    })
}

/// Extracts every entry under `dest`, refusing anything that would land
/// outside it.
fn extract(zip_bytes: &[u8], dest: &Path) -> Result<()> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .context("the archive is not a readable .zip")?;
    if archive.len() > MAX_ENTRIES {
        bail!("the archive has too many entries ({})", archive.len());
    }
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .with_context(|| format!("reading entry {i} of the archive"))?;
        // `enclosed_name` is the zip crate's zip-slip guard: it refuses `..`
        // and yields only components that stay inside the target (an absolute
        // or drive-prefixed entry name is normalised into the package).
        let Some(rel) = entry.enclosed_name() else {
            let name = entry
                .name()
                .map(|n| n.to_string())
                .unwrap_or_else(|_| String::from("<unreadable>"));
            bail!(
                "the archive contains an unsafe path: {}",
                sanitize_log(&name)
            );
        };
        let out = dest.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)
                .with_context(|| format!("cannot create {}", out.display()))?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }
        // Bound the bytes actually written, not the size the archive claims:
        // the header can lie, and the copy is where the disk fills.
        let budget = MAX_UNCOMPRESSED.saturating_sub(total);
        let mut file = std::fs::File::create(&out)
            .with_context(|| format!("cannot write {}", out.display()))?;
        let written = std::io::copy(&mut entry.by_ref().take(budget + 1), &mut file)
            .with_context(|| format!("cannot write {}", out.display()))?;
        if written > budget {
            bail!(
                "the archive unpacks to more than {} MiB",
                MAX_UNCOMPRESSED / (1024 * 1024)
            );
        }
        total += written;
    }
    Ok(())
}

/// The folder that holds `manifest.json`: the scratch root, or the single
/// top-level folder inside it.
fn package_root(scratch: &Path) -> PathBuf {
    if scratch.join("manifest.json").is_file() {
        return scratch.to_path_buf();
    }
    if let Ok(entries) = std::fs::read_dir(scratch) {
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("manifest.json").is_file())
            .collect();
        if dirs.len() == 1 {
            return dirs.remove(0);
        }
    }
    // No manifest anywhere: `load` reports it with the usual message.
    scratch.to_path_buf()
}

fn nonce() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// Removes the scratch folder unless the install consumed it.
struct Scratch {
    dir: PathBuf,
    keep: bool,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn manifest(id: &str) -> String {
        format!(
            r#"{{
                "manifestVersion": 0,
                "id": "{id}",
                "name": "Test mod",
                "version": "0.1.0",
                "apiVersion": "0.1",
                "entry": {{ "type": "wasm", "path": "mod.wasm" }},
                "capabilities": {{ "ui.theme": {{}} }}
            }}"#
        )
    }

    /// Builds a zip in memory. `entries` are `(path, bytes)`.
    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut out);
            let opts = zip::write::SimpleFileOptions::default();
            for (name, bytes) in entries {
                w.start_file(*name, opts).expect("start_file");
                w.write_all(bytes).expect("write");
            }
            w.finish().expect("finish");
        }
        out.into_inner()
    }

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "slaq-install-{name}-{}-{}",
            std::process::id(),
            nonce()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    /// No scratch or old copy is left behind in the parent of the mods dir.
    fn assert_no_leftovers(root: &Path) {
        let leftovers: Vec<String> = std::fs::read_dir(root)
            .expect("read root")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(".install-") || n.starts_with(".old-"))
            .collect();
        assert!(leftovers.is_empty(), "left behind: {leftovers:?}");
    }

    #[test]
    fn installs_a_package_at_its_manifest_id() {
        let root = tmp("ok");
        let mods = root.join("mods");
        let bytes = zip(&[
            ("manifest.json", manifest("dev.test.ok").as_bytes()),
            ("mod.wasm", b"not really wasm"),
        ]);
        let installed = from_zip(&bytes, &mods, false).expect("install");
        assert_eq!(installed.id, "dev.test.ok");
        assert_eq!(installed.dir, mods.join("dev.test.ok"));
        assert!(installed.dir.join("manifest.json").is_file());
        assert!(installed.dir.join("mod.wasm").is_file());
        // The scratch folder does not outlive the call, and it is not inside
        // the mods dir (where the scanner would take it for a mod).
        assert_no_leftovers(&root);
        let in_mods: Vec<String> = std::fs::read_dir(&mods)
            .expect("read mods")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(in_mods, vec!["dev.test.ok".to_string()]);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_single_toplevel_folder_is_accepted() {
        let root = tmp("folder");
        let mods = root.join("mods");
        let bytes = zip(&[
            (
                "light-theme/manifest.json",
                manifest("dev.test.folder").as_bytes(),
            ),
            ("light-theme/mod.wasm", b"x"),
        ]);
        let installed = from_zip(&bytes, &mods, false).expect("install");
        assert_eq!(installed.id, "dev.test.folder");
        assert!(installed.dir.join("mod.wasm").is_file());
        assert_no_leftovers(&root);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn zip_slip_is_refused() {
        let root = tmp("slip");
        let mods = root.join("mods");
        let bytes = zip(&[
            ("manifest.json", manifest("dev.test.slip").as_bytes()),
            ("mod.wasm", b"x"),
            ("../escaped.txt", b"nope"),
        ]);
        let err = from_zip(&bytes, &mods, false).err().expect("must refuse");
        assert!(
            format!("{err:#}").contains("unsafe path"),
            "unexpected error: {err:#}"
        );
        // Nothing escaped, and the scratch folder is gone.
        assert!(!root.join("escaped.txt").exists());
        assert_no_leftovers(&root);
        std::fs::remove_dir_all(&root).ok();
    }

    /// An absolute entry may be refused or normalised *inside* the package; the
    /// one thing that must never happen is a write outside it. (The writer used
    /// by this test strips the leading `/`, so this covers the normalisation
    /// path; `zip_slip_is_refused` covers the refusal path with `..`.)
    #[test]
    fn an_absolute_path_cannot_escape_the_package() {
        let root = tmp("absolute");
        let mods = root.join("mods");
        let escaped = std::env::temp_dir().join(format!(
            "slaq-install-escaped-{}-{}.txt",
            std::process::id(),
            nonce()
        ));
        let name = escaped.to_string_lossy().into_owned();
        let bytes = zip(&[
            ("manifest.json", manifest("dev.test.absolute").as_bytes()),
            ("mod.wasm", b"x"),
            (name.as_str(), b"nope"),
        ]);
        let _ = from_zip(&bytes, &mods, false);
        assert!(!escaped.exists(), "an absolute entry escaped the package");
        assert_no_leftovers(&root);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_installed_mod_is_replaced_only_with_force() {
        let root = tmp("force");
        let mods = root.join("mods");
        let first = zip(&[
            ("manifest.json", manifest("dev.test.force").as_bytes()),
            ("mod.wasm", b"first"),
        ]);
        from_zip(&first, &mods, false).expect("first install");
        let installed = mods.join("dev.test.force");
        assert_eq!(
            std::fs::read(installed.join("mod.wasm")).expect("read"),
            b"first"
        );

        let second = zip(&[
            ("manifest.json", manifest("dev.test.force").as_bytes()),
            ("mod.wasm", b"second"),
        ]);
        let err = from_zip(&second, &mods, false)
            .err()
            .expect("must not replace");
        assert!(
            format!("{err:#}").contains("already installed"),
            "unexpected error: {err:#}"
        );
        from_zip(&second, &mods, true).expect("forced install");
        // The content really changed: a no-op "replace" would pass otherwise.
        assert_eq!(
            std::fs::read(installed.join("mod.wasm")).expect("read"),
            b"second"
        );
        assert_no_leftovers(&root);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_package_without_a_manifest_is_refused() {
        let root = tmp("nomanifest");
        let mods = root.join("mods");
        let bytes = zip(&[("mod.wasm", b"x")]);
        let err = from_zip(&bytes, &mods, false).err().expect("must refuse");
        assert!(
            format!("{err:#}").contains("not a valid mod package"),
            "unexpected error: {err:#}"
        );
        assert_no_leftovers(&root);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_oversized_component_is_refused() {
        let root = tmp("bigwasm");
        let mods = root.join("mods");
        let big = vec![0u8; super::super::MAX_COMPONENT_BYTES + 1];
        let bytes = zip(&[
            ("manifest.json", manifest("dev.test.bigwasm").as_bytes()),
            ("mod.wasm", &big),
        ]);
        let err = from_zip(&bytes, &mods, false).err().expect("must refuse");
        assert!(
            format!("{err:#}").contains("larger than"),
            "unexpected error: {err:#}"
        );
        assert_no_leftovers(&root);
        std::fs::remove_dir_all(&root).ok();
    }
}
