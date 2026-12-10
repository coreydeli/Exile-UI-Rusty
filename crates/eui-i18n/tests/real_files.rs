//! Parses the real `data/english/{UI,client}.txt` shipped with the repository.

use std::path::{Path, PathBuf};

use eui_i18n::{I18n, LangFile, available_languages};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root exists")
}

fn load_file(name: &str) -> LangFile {
    let path = repo_root().join("data/english").join(name);
    LangFile::load(&path, &format!("english/{name}")).expect("file readable")
}

#[test]
fn english_ui_txt_loads_without_warnings() {
    let f = load_file("UI.txt");
    assert!(f.warnings().is_empty(), "unexpected warnings: {:?}", f.warnings());
    assert!(f.len() > 500, "only {} keys", f.len());
    assert_eq!(f.get("global_success").unwrap(), ["successful"]);
    // repeated keys concatenate into one flat list
    assert_eq!(f.get("global_delete").unwrap(), ["delete", "del", "deleted"]);
    assert_eq!(f.get("translator").unwrap(), ["translators:", "lailloken"]);
}

#[test]
fn english_client_txt_loads_without_warnings() {
    let f = load_file("client.txt");
    assert!(f.warnings().is_empty(), "unexpected warnings: {:?}", f.warnings());
    assert_eq!(f.get("log_level").unwrap(), ["is now level"]);
    assert_eq!(f.get("log_whois").unwrap(), ["is a level ", " in the"]);
    assert_eq!(f.get("log_whois_class").unwrap(), ["level ", " in the"]);
    assert_eq!(f.get("log_killed").unwrap(), ["You have killed ", " monsters"]);
    assert_eq!(f.get("system_parenthesis").unwrap(), ["(", ")"]);
    assert_eq!(f.get("system_fullstop").unwrap(), ["."]);
    // inner quotes survive (even count)
    assert!(
        f.get("log_betrayal")
            .unwrap()
            .contains(&"Guff \"Tiny\" Grenn:".to_owned())
    );
    // the item-affix pattern `"#"` is stored as `"` + `"`  (the `#` is the split char)
    assert_eq!(f.get("items_affix").unwrap(), ["\"", "\""]);
    // keys with spaces and `%`
    assert_eq!(f.get("items_heist brooches").unwrap(), ["Heist Brooches"]);
    assert_eq!(f.get("mods_armour_%").unwrap(), ["% increased Armour"]);
}

#[test]
fn i18n_layers_load_from_assets() {
    let i = I18n::load(&repo_root(), "english", Some("english")).expect("load");
    assert_eq!(i.ui_lang(), "english");
    assert_eq!(i.client_lang(), "english");
    assert!(i.is_english_client());
    assert_eq!(i.warnings().count(), 0);

    assert_eq!(i.tr("global_success"), "successful");
    assert_eq!(i.tr("global_colon"), ":");
    assert_eq!(i.tr("does_not_exist"), "0000");
    assert_eq!(i.tr_n("translator", 2), "lailloken");
    // client.txt keys are available through the same API
    assert_eq!(i.tr("items_class"), "Item Class:");
    assert_eq!(i.tr_trim_colon("items_class", 1), "Item Class");

    assert!(i.matches("You have killed 1,234 monsters", "log_killed"));
    assert!(i.matches(": Foo (Witch) is now level 5", "log_level"));
    assert_eq!(
        i.trim("You have killed 1,234 monsters", "log_killed", ""),
        "1,234"
    );

    // prefix scan used by the item parser
    let classes: Vec<_> = i.with_prefix("items_class_").map(|(k, _)| k.to_owned()).collect();
    assert!(classes.iter().any(|k| k == "items_class_Body Armours"));
}

#[test]
fn unknown_client_language_has_no_overlay() {
    let i = I18n::load(&repo_root(), "english", Some("klingon")).expect("load");
    assert_eq!(i.client_lang(), "unknown");
    assert_eq!(i.tr("global_success"), "successful");
    assert!(!i.matches("is now level", "log_level"));
    // missing UI language falls back to english
    let i = I18n::load(&repo_root(), "klingon", None).expect("load");
    assert_eq!(i.ui_lang(), "english");
}

#[test]
fn available_languages_lists_directories_with_ui_txt() {
    let langs = available_languages(&repo_root());
    assert!(langs.contains(&"english".to_owned()), "{langs:?}");
    assert!(!langs.contains(&"global".to_owned()));
}
