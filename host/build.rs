//! On Windows, puts Kymo's icon into kymo.exe (`kymo.rc`); elsewhere,
//! nothing.

fn main() {
    println!("cargo:rerun-if-changed=kymo.rc");
    println!("cargo:rerun-if-changed=assets/kymo.ico");
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        embed_resource::compile("kymo.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("kymo.rc compiles: a resource compiler, rc.exe or windres, is needed");
    }
}
