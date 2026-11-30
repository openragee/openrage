use std::path::PathBuf;
use std::sync::Arc;

use or_io::container::rpf::crypto::{extract_keys, ExtractionProgress, Gta5RetailCryptoProvider};
use or_io::container::RpfCryptoProvider;
use or_io::gta5::data::ptx_clip_regions::ClipRegionTable;
use or_title::{build_vfs_for_install, load_clip_regions, GtaInstall};

fn install_dir_from_env() -> Option<PathBuf> {
    let raw = std::env::var("GTA_PTFX_GTA_INSTALL").ok()?;
    let path = PathBuf::from(raw);
    if path.is_dir() {
        Some(path)
    } else {
        None
    }
}

#[test]
fn resolve_atlas_dims_matches_engine_table() {
    let Some(install) = install_dir_from_env() else {
        or_test_support::skip_corpus(
            "resolve_atlas_dims_matches_engine_table",
            "set GTA_PTFX_GTA_INSTALL to a GTA V install dir to run this test",
        );
        return;
    };
    let exe = install.join("GTA5.exe");
    if !exe.exists() {
        or_test_support::skip_corpus(
            "resolve_atlas_dims_matches_engine_table",
            format_args!("{} not present", exe.display()),
        );
        return;
    }

    let progress = move |_: ExtractionProgress| {};
    let keys = match extract_keys(&exe, &progress) {
        Ok(k) => Arc::new(k),
        Err(e) => {
            or_test_support::skip_corpus(
                "resolve_atlas_dims_matches_engine_table",
                format_args!("key extraction failed ({e})"),
            );
            return;
        }
    };
    let provider: Arc<dyn RpfCryptoProvider> = Arc::new(Gta5RetailCryptoProvider::new(keys));
    let vfs = build_vfs_for_install(&GtaInstall { root: install }, provider).unwrap();
    let table = load_clip_regions(&vfs).unwrap();

    fn lookup(table: &ClipRegionTable, name: &str) -> Option<(u32, u32)> {
        let hash = or_io::string_hash(name.as_bytes());
        table.get_by_hash(hash).map(|e| (e.num_rows, e.num_columns))
    }

    let glow = lookup(&table, "ptfx_glow_rgb").expect("ptfx_glow_rgb in table");
    let wispy = lookup(&table, "ptfx_smoke_wispy_anim").expect("ptfx_smoke_wispy_anim in table");
    eprintln!("ptfx_glow_rgb         dims = {glow:?}");
    eprintln!("ptfx_smoke_wispy_anim dims = {wispy:?}");

    let upper = lookup(&table, "PTFX_GLOW_RGB").expect("uppercase still hits table");
    assert_eq!(upper, glow);
}
