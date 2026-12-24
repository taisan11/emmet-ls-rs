//! Criterion benchmarks for the Emmet engine (markup expansion, CSS
//! expansion, abbreviation extraction).

use std::sync::OnceLock;

use criterion::{black_box, criterion_group, criterion_main, Criterion};
use emmet_ls_rs::abbreviation;
use emmet_ls_rs::emmet::{self, ExpandOptions, Profile, Registry, Syntax};

fn reg() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(Registry::builtin)
}

fn bench_registry_build(c: &mut Criterion) {
    c.bench_function("registry::builtin()", |b| b.iter(Registry::builtin));
}

fn bench_markup(c: &mut Criterion) {
    let registry = reg();
    let opts = ExpandOptions::new("");
    let syntax = Syntax::Markup { profile: Profile::Html };
    let cases: &[(&str, &str)] = &[
        ("div", "div"),
        ("ul>li.item$*3", "ul>li.item$*3"),
        ("a:link", "a:link"),
        ("input:t (alias chain)", "input:t"),
        ("boilerplate (!)", "!"),
        ("p*2>lorem", "p*2>lorem"),
        ("table+", "table+"),
        ("nested 10 items", "ul>li.item$*10>a{Item $}+p{Desc}"),
    ];
    let mut group = c.benchmark_group("markup");
    for (name, abbr) in cases {
        group.bench_function(*name, |b| {
            b.iter(|| emmet::expand(black_box(abbr), syntax, &opts, true, registry, None))
        });
    }
    group.finish();
}

fn bench_markup_wrap(c: &mut Criterion) {
    let registry = reg();
    let opts = ExpandOptions::new("");
    let syntax = Syntax::Markup { profile: Profile::Html };
    let text = "one\ntwo\nthree";
    c.bench_function("wrap: ul>li* + 3 lines", |b| {
        b.iter(|| emmet::expand(black_box("ul>li*"), syntax, &opts, false, registry, Some(text)))
    });
}

fn bench_css(c: &mut Criterion) {
    let registry = reg();
    let opts = ExpandOptions::new("");
    let cases: &[(&str, &str)] = &[
        ("m10", "m10"),
        ("bd (snippet fields)", "bd"),
        ("d:ib (keyword initials)", "d:ib"),
        ("@m (raw snippet)", "@m"),
        ("margin-top10 (full name)", "margin-top10"),
        ("fuzzy: colo", "colo"),
    ];
    let mut group = c.benchmark_group("css");
    for (name, abbr) in cases {
        group.bench_function(*name, |b| {
            b.iter(|| emmet::expand(black_box(abbr), Syntax::Css, &opts, true, registry, None))
        });
    }
    group.finish();
}

fn bench_extract(c: &mut Criterion) {
    let html = "  ul>li.item$*3";
    let html_cursor = html.len();
    let css = "  m10";
    let css_cursor = css.len();
    c.bench_function("extract markup", |b| {
        b.iter(|| {
            abbreviation::extract(
                black_box(html),
                html_cursor,
                Syntax::Markup { profile: Profile::Html },
            )
        })
    });
    c.bench_function("extract css", |b| {
        b.iter(|| abbreviation::extract(black_box(css), css_cursor, Syntax::Css))
    });
}

criterion_group!(
    benches,
    bench_registry_build,
    bench_markup,
    bench_markup_wrap,
    bench_css,
    bench_extract
);
criterion_main!(benches);
