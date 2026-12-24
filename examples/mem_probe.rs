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
    println!("at start:                      {} KiB", rss_kib());

    let registry = Registry::builtin();
    println!("after Registry::builtin():     {} KiB", rss_kib());

    // Sizes of the registry itself.
    let markup: usize = registry
        .markup_abbreviations
        .iter()
        .map(|(k, v)| k.capacity() + v.capacity() + 2 * std::mem::size_of::<String>())
        .sum::<usize>();
    let markup_snips: usize = registry
        .markup_snippets
        .iter()
        .map(|(k, v)| k.capacity() + v.capacity() + 2 * std::mem::size_of::<String>())
        .sum::<usize>();
    let css: usize = registry
        .css_snippets
        .iter()
        .map(|(k, v)| k.capacity() + v.capacity() + 2 * std::mem::size_of::<String>())
        .sum::<usize>();
    let css_props: usize = registry
        .css_properties
        .iter()
        .map(|(k, v)| k.capacity() + v.capacity() + 2 * std::mem::size_of::<String>())
        .sum::<usize>()
        + registry.css_property_names.capacity() * std::mem::size_of::<String>();
    println!(
        "  registry string data (approx): markup={}KiB markup_snippets={}KiB css={}KiB css_index={}KiB",
        markup / 1024,
        markup_snips / 1024,
        css / 1024,
        css_props / 1024
    );
    println!(
        "  entry counts: markup={} markup_snippets={} css={} css_props={}",
        registry.markup_abbreviations.len(),
        registry.markup_snippets.len(),
        registry.css_snippets.len(),
        registry.css_properties.len()
    );

    // Simulate a large document didOpen: 1 MiB text + parse.
    let big = "x".repeat(1024 * 1024);
    println!("after 1 MiB String:            {} KiB", rss_kib());

    // JSON round-trip like async-lsp does (raw → Value → typed params).
    let json = serde_json::json!({ "text": big });
    println!("after Value tree (+1 MiB):     {} KiB", rss_kib());
    let parsed: String = serde_json::from_value(json)
        .map(|v: std::collections::HashMap<String, String>| v["text"].clone())
        .unwrap_or_default();
    println!("after typed params (+1 MiB):   {} KiB", rss_kib());
    drop(parsed);
    println!("after dropping copies:         {} KiB", rss_kib());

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
    println!("after 1000 expansions:         {} KiB", rss_kib());
}
