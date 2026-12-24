//! Memory usage probe: prints RSS (via `ps`) at several stages.

use emmet_ls_rs::emmet::{snippets::Registry, ExpandOptions, Profile, Syntax};

fn rss_kib() -> u64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0)
}

fn main() {
    println!("at start:                       {} KiB", rss_kib());

    let registry = Registry::builtin();
    println!(
        "after Registry::builtin():      {} KiB  (built-in data is static: no JSON parsing, no heap)",
        rss_kib()
    );
    println!(
        "  entry counts: markup={} css={} css_properties={}",
        registry.markup_keys().len(),
        registry.css_keys().len(),
        registry.css_property_names().count()
    );

    // User extensions (the only heap-resident registry data).
    let mut extended = registry.clone();
    let user = serde_json::json!({
        "html": { "abbreviations": { "hero": "section.hero>h1" } },
        "css": { "snippets": { "mycolor": "color: red;" } }
    });
    extended.merge_user_json(&user).unwrap();
    println!("after merging user snippets:    {} KiB", rss_kib());

    // Simulate a large document didOpen: 1 MiB text + parse.
    let big = "x".repeat(1024 * 1024);
    println!("after 1 MiB String:             {} KiB", rss_kib());

    // JSON round-trip like async-lsp does (raw → Value → typed params).
    let json = serde_json::json!({ "text": big });
    println!("after Value tree (+1 MiB):      {} KiB", rss_kib());
    let parsed: String = serde_json::from_value::<std::collections::HashMap<String, String>>(json)
        .map(|v| v["text"].clone())
        .unwrap_or_default();
    println!("after typed params (+1 MiB):    {} KiB", rss_kib());
    drop(parsed);
    println!("after dropping copies:          {} KiB", rss_kib());

    // Typical expansion work.
    let opts = ExpandOptions::new("");
    for _ in 0..1000 {
        let _ = emmet_ls_rs::emmet::expand(
            "ul>li.item$*10>a{Item}",
            Syntax::Markup { profile: Profile::Html },
            &opts,
            true,
            &registry,
            None,
        );
    }
    println!("after 1000 expansions:          {} KiB", rss_kib());
}
