//! On Windows, puts Kymo's icon into kymo-ui.exe (`kymo-ui.rc`); elsewhere,
//! nothing.

fn main() {
    println!("cargo:rerun-if-changed=kymo-ui.rc");
    println!("cargo:rerun-if-changed=../assets/kymo.ico");
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        embed_resource::compile("kymo-ui.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("kymo-ui.rc compiles: a resource compiler, rc.exe or windres, is needed");
    }
}
