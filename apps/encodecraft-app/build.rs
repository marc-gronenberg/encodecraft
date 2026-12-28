fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if let Err(e) = craft_i18n_build::Catalogs::new("encodecraft").app_dir("locales").write("craft_i18n.rs") {
        println!("cargo::error={e}");
    }
}
