fn main() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        for f in ["a.txt", "src/main.rs", "b.txt", "nope.txt"] {
            match svn_core::svn::diff("/tmp/stonesvn-wc", f, None, None).await {
                Ok(d) => println!(
                    "OK {f} path={} old={} new={} len={} head={:?}",
                    d.path,
                    d.old_revision,
                    d.new_revision,
                    d.diff.len(),
                    d.diff.lines().next()
                ),
                Err(e) => println!("ERR {f}: {e}"),
            }
        }
    });
}
