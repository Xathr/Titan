//! Works out which release this build is (see the server's build_version.rs).

include!("../titan-server/build_version.rs");

fn main() {
    println!("cargo:rerun-if-changed=../titan-server/build_version.rs");
    release_version();
}
