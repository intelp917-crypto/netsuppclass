//! The installer rules of 2.0 that a build alone cannot show: it is one MSI
//! source, one file, dual-purpose (per-machine when the person may, per-user
//! otherwise), with an entry in Apps & features, an upgrade path, repair and
//! an uninstaller of its own. The real install, repair, upgrade and uninstall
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
fn the_installer_is_one_dual_purpose_package() {
    let wxs = read("packaging/netsupp.wxs");
    for needle in [
        "Scope=\"perUserOrMachine\"",
        "ProgramFiles6432Folder",
        "ProgramMenuFolder",
        "netsupp-ui.exe",
        "netsupp.exe",
        "NetSuppUninstall.exe",
        "MajorUpgrade",
        "AllowSameVersionUpgrades=\"yes\"",
        "ARPPRODUCTICON",
        "AppIcon",
        "StartStudentAgent",
        "Root=\"HKMU\"",
    ] {
        assert!(
            wxs.contains(needle),
            "packaging/netsupp.wxs must contain {needle}"
        );
    }
    assert!(
        !wxs.contains("$(var.Scope)"),
        "one file must not be built twice for two scopes"
    );
    assert_eq!(
        wxs.matches("UpgradeCode=").count(),
        1,
        "one product has one upgrade code"
    );

    let uninstaller = read("resources/uninstall.cs");
    let window = read("resources/uninstall.xaml");
    for needle in ["msiexec.exe", "/x", "runas", "DisplayName"] {
        assert!(
            uninstaller.contains(needle),
            "resources/uninstall.cs must contain {needle}"
        );
    }
    for needle in ["DataCheck", "ProgressPanel", "ResultPanel"] {
        assert!(
            window.contains(needle),
            "resources/uninstall.xaml must contain {needle}"
        );
    }
}

#[test]
fn the_build_script_builds_one_file_and_stamps_the_build() {
    let script = read("tools/msi.sh");
    for needle in [
        "BUILD_NUMBER",
        "ProductVersion",
        "NetSuppClassroom-$MSI_VERSION.msi",
        "wix msi validate",
        "SHA256SUMS",
        "wix build",
    ] {
        assert!(
            script.contains(needle),
            "tools/msi.sh must contain {needle}"
        );
    }
    assert!(
        !script.contains("NETSUPP_MSI_SCOPES"),
        "one file must not be built twice for two scopes"
    );
}
