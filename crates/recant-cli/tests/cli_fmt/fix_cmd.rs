#![doc = "End-to-end tests for one-shot `recant fix` (`lint --fix` + `fmt` in one idempotent pass)."]

use crate::cli_json::parse as parse_json;
use crate::support::{TempDir, recant, recant_in};
use recant_cli::exit::Exit;
use std::fs;

const MESSY_FIXABLE: &str =
    "edition \"2027\"\nx:u32\ny:u32\nfn main(){x+=0;x+=y;x-=y;x+=1}\n// run: [3, 5] -> [4, 5]\n";
const ADVISORY_ONLY: &str =
    "edition \"2027\"\n\nx: u32\ny: u32\nfn main() {\n  if x == x {\n    y += 1\n  }\n}\n";
const SYNTAX_BROKEN: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += \n}\n";

#[test]
fn fix_applies_lint_rewrites_and_formatting_in_one_idempotent_pass() {
    let dir = TempDir::new("fix-idempotent");
    let file = dir.path().join("kernel.rc");
    fs::write(&file, MESSY_FIXABLE).expect("write kernel.rc");
    let path = file.to_str().expect("UTF-8");

    let chk = recant(&["fix", "--check", "--json", path]);
    assert_eq!(chk.code, Exit::Diagnostics, "{chk:?}");
    assert!(chk.err.is_empty(), "{chk:?}");
    let chk_json = parse_json(&chk.out);
    assert_eq!(chk_json.at("schema").as_str(), "recant.fix.v1");
    assert_eq!(chk_json.at("mode").as_str(), "check");
    assert!(!chk_json.at("ok").as_bool());
    assert_eq!(chk_json.at("files_scanned").as_i128(), 1);
    assert_eq!(chk_json.at("files_changed").as_i128(), 1);
    assert_eq!(chk_json.at("lint_fixes_applied").as_i128(), 0);
    assert!(
        chk_json.at("lint_fixes_pending").as_i128() >= 2,
        "{chk_json:?}"
    );
    assert_eq!(chk_json.at("formatting_changes").as_i128(), 1);
    assert_eq!(chk_json.at("remaining_diagnostics").as_i128(), 0);
    let chk_lints = chk_json.at("lints").as_arr();
    assert!(chk_lints.len() >= 2, "{chk_json:?}");
    assert!(
        chk_lints.iter().all(|l| !l.at("fixed").as_bool()),
        "--check --json must emit fixed:false for every lint: {chk_lints:?}"
    );
    let chk_human = recant(&["fix", "--check", path]);
    assert_eq!(chk_human.code, Exit::Diagnostics, "{chk_human:?}");
    assert!(
        chk_human.out.contains("files would change")
            && !chk_human.out.contains("files changed")
            && !chk_human.out.contains("lint fixes applied"),
        "{chk_human:?}"
    );
    assert_eq!(
        fs::read_to_string(&file).expect("read after check"),
        MESSY_FIXABLE,
        "--check must not modify file"
    );

    let diff_human = recant(&["fix", "--diff", path]);
    assert_eq!(diff_human.code, Exit::Diagnostics, "{diff_human:?}");
    assert!(diff_human.out.contains("--- a/"), "{diff_human:?}");
    assert!(diff_human.out.contains("+++ b/"), "{diff_human:?}");
    assert_eq!(
        fs::read_to_string(&file).expect("read after diff"),
        MESSY_FIXABLE,
        "--diff must not modify file"
    );

    let diff_json_r = recant(&["fix", "--diff", "--json", path]);
    assert_eq!(diff_json_r.code, Exit::Diagnostics, "{diff_json_r:?}");
    let diff_json = parse_json(&diff_json_r.out);
    assert_eq!(diff_json.at("mode").as_str(), "diff");
    assert!(
        diff_json
            .at("lints")
            .as_arr()
            .iter()
            .all(|l| !l.at("fixed").as_bool()),
        "--diff --json must emit fixed:false for every lint: {diff_json:?}"
    );
    assert!(
        diff_json.at("files")[0]
            .at("diff")
            .as_str()
            .contains("--- a/"),
        "{diff_json:?}"
    );

    let applied = recant(&["fix", "--json", path]);
    assert_eq!(
        (applied.code, applied.err.as_str()),
        (Exit::Ok, ""),
        "{applied:?}"
    );
    let app_json = parse_json(&applied.out);
    assert_eq!(app_json.at("mode").as_str(), "write");
    assert!(app_json.at("ok").as_bool());
    assert_eq!(app_json.at("files_scanned").as_i128(), 1);
    assert_eq!(app_json.at("files_changed").as_i128(), 1);
    assert!(
        app_json.at("lint_fixes_applied").as_i128() >= 2,
        "{app_json:?}"
    );
    assert_eq!(app_json.at("lint_fixes_pending").as_i128(), 0);
    assert_eq!(app_json.at("formatting_changes").as_i128(), 1);
    assert_eq!(app_json.at("remaining_lints").as_i128(), 0);
    assert_eq!(app_json.at("remaining_diagnostics").as_i128(), 0);
    assert!(
        app_json
            .at("lints")
            .as_arr()
            .iter()
            .all(|l| l.at("fixed").as_bool()),
        "write --json must mark applied lints fixed:true: {app_json:?}"
    );

    let after_first = fs::read_to_string(&file).expect("read after fix");
    assert!(!after_first.contains("x += 0"), "{after_first}");
    assert!(!after_first.contains("x -= y"), "{after_first}");
    assert!(after_first.contains("x += 1"), "{after_first}");

    let check_clean = recant(&["fix", "--check", "--json", path]);
    assert_eq!(
        (check_clean.code, check_clean.err.as_str()),
        (Exit::Ok, ""),
        "{check_clean:?}"
    );
    let clean_json = parse_json(&check_clean.out);
    assert!(clean_json.at("ok").as_bool());
    assert!(clean_json.at("clean").as_bool());
    assert_eq!(clean_json.at("files_changed").as_i128(), 0);
    assert_eq!(clean_json.at("lint_fixes_applied").as_i128(), 0);
    assert_eq!(clean_json.at("formatting_changes").as_i128(), 0);
    assert_eq!(clean_json.at("remaining_lints").as_i128(), 0);
    assert_eq!(clean_json.at("remaining_diagnostics").as_i128(), 0);

    let second = recant(&["fix", path]);
    assert_eq!(second.code, Exit::Ok, "{second:?}");
    assert_eq!(
        fs::read_to_string(&file).expect("read after second fix"),
        after_first
    );

    assert_eq!(recant(&["check", path]).code, Exit::Ok);
    assert_eq!(recant(&["fmt", "--check", path]).code, Exit::Ok);
    let tested = recant(&["test", path, "--engine", "both"]);
    assert_eq!(tested.code, Exit::Ok, "{tested:?}");
}

#[test]
fn fix_reports_remaining_advisory_lints_diagnostics_and_default_project_discovery() {
    let dir = TempDir::new("fix-project");
    fs::write(
        dir.path().join("recant.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[test]\nroots = [\"src\"]\n",
    )
    .expect("manifest");
    fs::create_dir_all(dir.path().join("src")).expect("mkdir src");
    fs::write(dir.path().join("src/fixable.rc"), MESSY_FIXABLE).expect("fixable");
    fs::write(dir.path().join("src/advisory.rc"), ADVISORY_ONLY).expect("advisory");
    fs::write(dir.path().join("src/broken.rc"), SYNTAX_BROKEN).expect("broken");

    let r = recant_in(dir.path(), &["fix", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.is_empty(), "JSON mode must not pollute stderr: {r:?}");
    let doc = parse_json(&r.out);
    assert!(!doc.at("ok").as_bool());
    assert_eq!(doc.at("files_scanned").as_i128(), 3);
    assert_eq!(doc.at("files_changed").as_i128(), 1);
    assert!(doc.at("lint_fixes_applied").as_i128() >= 2, "{doc:?}");
    assert!(doc.at("remaining_lints").as_i128() >= 1, "{doc:?}");
    assert!(doc.at("remaining_diagnostics").as_i128() >= 1, "{doc:?}");
    assert_eq!(
        fs::read_to_string(dir.path().join("src/broken.rc")).expect("broken untouched"),
        SYNTAX_BROKEN
    );

    let excl = recant_in(
        dir.path(),
        &[
            "fix",
            "--check",
            "--json",
            "--exclude",
            "self-comparison",
            "src/fixable.rc",
            "src/advisory.rc",
        ],
    );
    assert_eq!(excl.code, Exit::Ok, "{excl:?}");

    let messy_adv = dir.path().join("src/messy_advisory.rc");
    fs::write(
        &messy_adv,
        "edition \"2027\"\nx:u32\ny:u32\nfn main(){if x==x{y+=1}}\n",
    )
    .expect("messy_advisory");
    let adv_res = recant_in(dir.path(), &["fix", "--json", "src/messy_advisory.rc"]);
    assert_eq!(adv_res.code, Exit::Diagnostics, "{adv_res:?}");
    let adv_json = parse_json(&adv_res.out);
    let adv_formatted = fs::read_to_string(&messy_adv).expect("read formatted messy_advisory");
    let expected_line = adv_formatted
        .lines()
        .position(|l| l.contains("x == x"))
        .expect("x == x line")
        + 1;
    let adv_lint = &adv_json.at("lints")[0];
    assert!(!adv_lint.at("fixed").as_bool());
    assert_eq!(
        adv_lint.at("line").as_i128(),
        expected_line as i128,
        "remaining lint line must match formatted file:\n{adv_formatted}\n{adv_lint:?}"
    );

    for bad in [
        &["fix", "--check", "--diff"][..],
        &["fix", "--nope"],
        &["fix", "--json", "--json"],
        &["fix", "--rule", "not-a-rule"],
    ] {
        assert_eq!(recant(bad).code, Exit::Usage, "{bad:?}");
    }
}
