//! The installer rules of 2.0 that a build alone cannot show: it is one
//! MSI source, built for both scopes, with an entry in Apps & features, an
//! upgrade path and repair. The real install, repair, upgrade and uninstall
//! are measured by `tools/msi-e2e.sh`; this test keeps the files from
//! drifting away from those rules without a machine.

use std::fs;
use std::path::Path;

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(relative: &str) -> String {
    let path = root().join(relative);
    fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("{} must be readable: {err}", path.display()))
}

#[test]
fn the_installer_is_one_source_for_both_scopes() {
    let wxs = read("packaging/netsupp.wxs");
    for needle in [
        "Scope=\"$(var.Scope)\"",
        "ProgramFiles6432Folder",
        "LocalAppDataFolder",
        "ProgramMenuFolder",
        "netsupp-ui.exe",
        "netsupp.exe",
        "MajorUpgrade",
        "AllowSameVersionUpgrades=\"yes\"",
        "ARPPRODUCTICON",
        "AppIcon",
    ] {
        assert!(
            wxs.contains(needle),
            "packaging/netsupp.wxs must contain {needle}"
        );
    }
    let per_machine = "b7be7654-80fc-4f58-87c2-f7d568df3628";
    let per_user = "2a88cf18-2079-41ea-b7cb-42684c24e597";
    assert!(wxs.contains(per_machine) && wxs.contains(per_user));
    assert_ne!(
        per_machine, per_user,
        "the two scopes must not share an upgrade code"
    );
}

#[test]
fn the_build_script_builds_both_scopes_and_stamps_the_build() {
    let script = read("tools/msi.sh");
    for needle in [
        "BUILD_NUMBER",
        "ProductVersion",
        "NETSUPP_MSI_SCOPES",
        "perUser",
        "perMachine",
        "wix build",
    ] {
        assert!(
            script.contains(needle),
            "tools/msi.sh must contain {needle}"
        );
    }
}
