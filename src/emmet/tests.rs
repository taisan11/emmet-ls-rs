use std::sync::OnceLock;
use super::*;

fn reg() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(Registry::builtin)
}

fn m(abbr: &str) -> String {
    expand(
        abbr,
        Syntax::Markup { profile: Profile::Html },
        &ExpandOptions::new(""),
        false,
        reg(),
        None,
    )
    .unwrap()
}

fn ms(abbr: &str) -> String {
    expand(
        abbr,
        Syntax::Markup { profile: Profile::Html },
        &ExpandOptions::new(""),
        true,
        reg(),
        None,
    )
    .unwrap()
}

fn wrap(abbr: &str, text: &str) -> String {
    expand(
        abbr,
        Syntax::Markup { profile: Profile::Html },
        &ExpandOptions::new(""),
        false,
        reg(),
        Some(text),
    )
    .unwrap()
}

fn jsx(abbr: &str) -> String {
    expand(
        abbr,
        Syntax::Markup { profile: Profile::Jsx },
        &ExpandOptions::new(""),
        false,
        reg(),
        None,
    )
    .unwrap()
}

fn c(abbr: &str) -> String {
    expand(abbr, Syntax::Css, &ExpandOptions::new(""), false, reg(), None).unwrap()
}

fn cs(abbr: &str) -> String {
    expand(abbr, Syntax::Css, &ExpandOptions::new(""), true, reg(), None).unwrap()
}

fn mr(abbr: &str, registry: &Registry) -> String {
    expand(
        abbr,
        Syntax::Markup { profile: Profile::Html },
        &ExpandOptions::new(""),
        false,
        registry,
        None,
    )
    .unwrap()
}

fn cr(abbr: &str, registry: &Registry) -> String {
    expand(abbr, Syntax::Css, &ExpandOptions::new(""), false, registry, None).unwrap()
}

#[test]
fn basic_elements() {
    assert_eq!(m("div"), "<div></div>");
    assert_eq!(m("div#header.main"), r#"<div id="header" class="main"></div>"#);
    assert_eq!(m("div[title=Hello]"), r#"<div title="Hello"></div>"#);
    assert_eq!(m("input[disabled]"), "<input type=\"text\" disabled>");
    assert_eq!(m("div[a=\"b c\"]"), r#"<div a="b c"></div>"#);
    assert_eq!(m("select:d"), "<select name=\"\" id=\"\" disabled></select>");
    assert_eq!(m("br"), "<br>");
    assert_eq!(m("div/"), "<div />");
    // Siblings are separated by newlines (emmet.io formatting).
    assert_eq!(m("div+p"), "<div></div>\n<p></p>");
    assert_eq!(m("div{hi}+p"), "<div>hi</div>\n<p></p>");
    // `a` carries `a[href]` from the snippet data.
    assert_eq!(m("a{click}"), r#"<a href="">click</a>"#);
}

#[test]
fn nesting_and_climb() {
    assert_eq!(m("div>p+span"), "<div>\n\t<p></p>\n\t<span></span>\n</div>");
    // Inline elements stay on the line of their parent.
    assert_eq!(m("div>p>span"), "<div>\n\t<p><span></span></p>\n</div>");
    assert_eq!(m("div>p^span"), "<div>\n\t<p></p>\n</div>\n<span></span>");
    assert_eq!(m("div>p>span^^em"), "<div>\n\t<p><span></span></p>\n</div>\n<em></em>");
    assert_eq!(m("div>p.a+.b"), "<div>\n\t<p class=\"a\"></p>\n\t<div class=\"b\"></div>\n</div>");
}

#[test]
fn multiplication() {
    assert_eq!(m("ul>li*3"), "<ul>\n\t<li></li>\n\t<li></li>\n\t<li></li>\n</ul>");
    assert_eq!(m("ul>li*2>span{$}"), "<ul>\n\t<li><span>1</span></li>\n\t<li><span>2</span></li>\n</ul>");
    assert_eq!(m("div*3"), "<div></div>\n<div></div>\n<div></div>");
}

#[test]
fn numbering() {
    assert_eq!(
        m("ul>li.item$*3"),
        "<ul>\n\t<li class=\"item1\"></li>\n\t<li class=\"item2\"></li>\n\t<li class=\"item3\"></li>\n</ul>"
    );
    assert_eq!(
        m("ul>li.item$$*3"),
        "<ul>\n\t<li class=\"item01\"></li>\n\t<li class=\"item02\"></li>\n\t<li class=\"item03\"></li>\n</ul>"
    );
    assert_eq!(
        m("ul>li.item$@-*3"),
        "<ul>\n\t<li class=\"item3\"></li>\n\t<li class=\"item2\"></li>\n\t<li class=\"item1\"></li>\n</ul>"
    );
    assert_eq!(
        m("ul>li.item$@3*3"),
        "<ul>\n\t<li class=\"item3\"></li>\n\t<li class=\"item4\"></li>\n\t<li class=\"item5\"></li>\n</ul>"
    );
}

#[test]
fn implicit_tags() {
    assert_eq!(m("ul>.item"), "<ul>\n\t<li class=\"item\"></li>\n</ul>");
    assert_eq!(m("table>tr>td"), "<table>\n\t<tr>\n\t\t<td></td>\n\t</tr>\n</table>");
    assert_eq!(m(".wrapper>.content"), "<div class=\"wrapper\">\n\t<div class=\"content\"></div>\n</div>");
    // Implicit tags come from the parent, not the previous sibling
    // (emmet.io behavior); inline parents fall back to `span`.
    assert_eq!(m("em>.x"), "<em><span class=\"x\"></span></em>");
    assert_eq!(m("p>.x"), "<p><span class=\"x\"></span></p>");
    assert_eq!(m("ul>.a+.b"), "<ul>\n\t<li class=\"a\"></li>\n\t<li class=\"b\"></li>\n</ul>");
    // Text-only nodes render without a tag.
    assert_eq!(m("div>{hello}"), "<div>hello</div>");
    assert_eq!(m("{test}"), "test");
}

#[test]
fn snippets_from_data() {
    // Alias chains: input:reset → input:button[type=reset] → input[...].
    assert_eq!(m("input:t"), r#"<input type="text" name="" id="">"#);
    assert_eq!(m("input"), "<input type=\"text\">");
    assert_eq!(m("input[type=checkbox]"), "<input type=\"checkbox\">");
    assert_eq!(m("img"), r#"<img src="" alt="">"#);
    assert_eq!(m("a:link"), r#"<a href="http://"></a>"#);
    assert_eq!(m("a:mail"), r#"<a href="mailto:"></a>"#);
    assert_eq!(m("bq"), "<blockquote></blockquote>");
    // link:css resolves through the `link` snippet (rel="stylesheet").
    assert_eq!(m("link:css"), r#"<link rel="stylesheet" href="style.css">"#);
    assert_eq!(m("script:src"), r#"<script src=""></script>"#);
    assert_eq!(m("meta:vp"), r#"<meta name="viewport" content="width=device-width, initial-scale=1.0">"#);
    assert_eq!(m("meta:utf"), r#"<meta http-equiv="Content-Type" content="text/html;charset=UTF-8">"#);
    // Variables are substituted.
    assert_eq!(m("html:xml"), r#"<html xmlns="http://www.w3.org/1999/xhtml"></html>"#);
    // Trailing-`+` convenience aliases.
    assert_eq!(m("ul+"), "<ul>\n\t<li></li>\n</ul>");
    assert_eq!(m("dl+"), "<dl>\n\t<dt></dt>\n\t<dd></dd>\n</dl>");
    assert_eq!(m("table+"), "<table>\n\t<tr>\n\t\t<td></td>\n\t</tr>\n</table>");
    assert_eq!(m("select+"), "<select name=\"\" id=\"\">\n\t<option value=\"\"></option>\n</select>");
    // Text snippets.
    assert_eq!(m("!!!"), "<!DOCTYPE html>");
    assert_eq!(m("c"), "<!--  -->");
}

#[test]
fn boilerplate() {
    let doc = m("!");
    assert_eq!(
        doc,
        "<!DOCTYPE html>\n\
         <html lang=\"en\">\n\
         \t<head>\n\
         \t\t<meta charset=\"utf-8\">\n\
         \t\t<meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\n\
         \t\t<title>Document</title>\n\
         \t</head>\n\
         \t<body></body>\n\
         </html>"
    );
    // Snippet mode keeps `${1:Document}` and puts `$0` in <body>.
    let doc_s = ms("!");
    assert!(doc_s.contains("<title>${1:Document}</title>"), "{doc_s}");
    assert!(doc_s.contains("<body>$0</body>"), "{doc_s}");
    assert!(doc_s.contains("content=\"width=${1:device-width}, initial-scale=${2:1.0}\""), "{doc_s}");
}

#[test]
fn groups() {
    assert_eq!(m("(div>p)*2"), "<div>\n\t<p></p>\n</div>\n<div>\n\t<p></p>\n</div>");
    assert_eq!(
        m("(span.b>span.c)*2"),
        "<span class=\"b\"><span class=\"c\"></span></span>\n<span class=\"b\"><span class=\"c\"></span></span>"
    );
    assert_eq!(m("div>(p+span)+em"), "<div>\n\t<p></p>\n\t<span></span>\n\t<em></em>\n</div>");
    // Climb out of a group.
    assert_eq!(m("(p^span)+em"), "<p></p>\n<span></span>\n<em></em>");
    // Group modifiers apply to each child.
    assert_eq!(m("(.row>.cell)*2"), "<div class=\"row\">\n\t<div class=\"cell\"></div>\n</div>\n<div class=\"row\">\n\t<div class=\"cell\"></div>\n</div>");
}

#[test]
fn lorem() {
    let out = m("p>lorem4");
    assert!(out.starts_with("<p>Lorem "), "{out}");
    assert!(out.ends_with("</p>"), "{out}");
    // 4 words → 3 spaces, all on one line.
    assert_eq!(out.matches(' ').count(), 3, "{out}");
    assert!(!out.contains('\n'), "{out}");
    let repeated = m("lorem*2");
    assert!(repeated.starts_with("<p>Lorem"));
    assert!(repeated.contains("</p>\n<p>"));
    // Two lorem expansions within one abbreviation differ.
    let twice = m("lorem4*2");
    let (first, second) = twice.split_once("</p>\n<p>").unwrap();
    assert_ne!(first.trim_start_matches("<p>"), second.trim_start_matches("<p>"));
}

#[test]
fn snippet_cursor() {
    assert_eq!(ms("div"), "<div>$0</div>");
    assert_eq!(ms("div{hi}"), "<div>hi$0</div>");
    assert_eq!(ms("ul>li*3"), "<ul>\n\t<li></li>\n\t<li></li>\n\t<li>$0</li>\n</ul>");
    assert_eq!(ms("br"), "<br>$0");
    assert_eq!(ms("div>p+span"), "<div>\n\t<p></p>\n\t<span>$0</span>\n</div>");
    // An explicit `${0}` field in an attribute wins over the implicit hole.
    assert_eq!(ms("a:link"), r#"<a href="http://$0"></a>"#);
    // An unmatched `$` in text expands to nothing (no enclosing repetition).
    assert_eq!(ms("div{cost: $5}"), "<div>cost: 5$0</div>");
    // Boolean attribute markers.
    assert_eq!(ms("button[disabled.]"), "<button disabled>$0</button>");
}

#[test]
fn snippet_text_escaping() {
    // Braces in attribute values are escaped for the snippet format.
    assert_eq!(ms("div[a={$}]"), r#"<div a="\{\}">$0</div>"#);
    // Plain mode emits placeholders instead of fields.
    assert_eq!(m("textarea"), r#"<textarea name="" id=""></textarea>"#);
}

#[test]
fn jsx_profile() {
    assert_eq!(jsx("div"), "<div />");
    assert_eq!(jsx("br"), "<br />");
    assert_eq!(jsx("div>p"), "<div>\n\t<p />\n</div>");
    assert_eq!(jsx("div{hi}"), "<div>hi</div>");
    assert_eq!(jsx("ul>li*2"), "<ul>\n\t<li />\n\t<li />\n</ul>");
}

#[test]
fn xhtml_profile() {
    let out = expand("br", Syntax::Markup { profile: Profile::Xhtml }, &ExpandOptions::new(""), false, reg(), None).unwrap();
    assert_eq!(out, "<br />");
}

#[test]
fn wrap_with_abbreviation() {
    // Wrapped text lands at the final cursor position.
    assert_eq!(wrap("div>p", "hello"), "<div>\n\t<p>hello</p>\n</div>");
    // Multi-line text is re-indented.
    assert_eq!(wrap("div>p", "a\nb"), "<div>\n\t<p>a\n\tb</p>\n</div>");
    // Explicit `$#` marker.
    assert_eq!(wrap("div>p{$#}", "x"), "<div>\n\t<p>x</p>\n</div>");
    // Multi-line text distributes across a matching repetition.
    assert_eq!(
        wrap("ul>li.item*2", "one\ntwo"),
        "<ul>\n\t<li class=\"item\">one</li>\n\t<li class=\"item\">two</li>\n</ul>"
    );
    assert_eq!(
        wrap("ul>li.item$*2", "one\ntwo"),
        "<ul>\n\t<li class=\"item1\">one</li>\n\t<li class=\"item2\">two</li>\n</ul>"
    );
    assert_eq!(
        wrap("table>tr*2>td", "a\nb"),
        "<table>\n\t<tr>\n\t\t<td>a</td>\n\t</tr>\n\t<tr>\n\t\t<td>b</td>\n\t</tr>\n</table>"
    );
    // Plain `div` wrap.
    assert_eq!(wrap("div", "content"), "<div>content</div>");
}

#[test]
fn user_snippets() {
    let mut r = Registry::builtin();
    r.merge_user_json(&serde_json::json!({
        "variables": { "lang": "ja" },
        "html": {
            "abbreviations": {
                "hero": "section.hero>h1{Hello}",
                "bq": "blockquote.cite"
            },
            "snippets": {
                "mydiv": "<div class=\"x\">${0}</div>"
            }
        },
        "css": {
            "snippets": { "mycolor": "color: red;" }
        }
    }))
    .unwrap();

    // User abbreviations are expanded through the abbreviation engine.
    assert_eq!(mr("hero", &r), "<section class=\"hero\">\n\t<h1>Hello</h1>\n</section>");
    // User entries override built-ins.
    assert_eq!(mr("bq", &r), "<blockquote class=\"cite\"></blockquote>");
    // Raw snippets are emitted verbatim (fields resolved).
    assert_eq!(mr("mydiv", &r), r#"<div class="x"></div>"#);
    // User variables override defaults (`doc` snippet uses ${lang}).
    assert!(mr("!", &r).contains("<html lang=\"ja\">"));
    // CSS snippets.
    assert_eq!(cr("mycolor", &r), "color: red;");
}

#[test]
fn indentation() {
    let opts = ExpandOptions::new("    ");
    assert_eq!(opts.unit, "  ");
    let out = expand("ul>li", Syntax::Markup { profile: Profile::Html }, &opts, false, reg(), None).unwrap();
    assert_eq!(out, "<ul>\n      <li></li>\n    </ul>");
    let opts = ExpandOptions::new("\t");
    assert_eq!(opts.unit, "\t");
    let out = expand("ul>li", Syntax::Markup { profile: Profile::Html }, &opts, false, reg(), None).unwrap();
    assert_eq!(out, "<ul>\n\t\t<li></li>\n\t</ul>");
    // Default unit for unindented lines: tab.
    assert_eq!(ExpandOptions::new("").unit, "\t");
}

#[test]
fn validity() {
    assert!(looks_like_markup_abbrev("div", reg()));
    assert!(looks_like_markup_abbrev("a:link", reg()));
    assert!(looks_like_markup_abbrev("div>p", reg()));
    assert!(looks_like_markup_abbrev(".wrapper", reg()));
    assert!(looks_like_markup_abbrev("#id", reg()));
    assert!(looks_like_markup_abbrev("lorem", reg()));
    assert!(looks_like_markup_abbrev("inp", reg()));
    assert!(!looks_like_markup_abbrev("hello", reg()));
    assert!(!looks_like_markup_abbrev("the", reg()));
}

#[test]
fn css_basics() {
    assert_eq!(c("m10"), "margin: 10px;");
    assert_eq!(c("m"), "margin: ;");
    assert_eq!(cs("m"), "margin: $0;");
    assert_eq!(c("w100p"), "width: 100%;");
    assert_eq!(c("m10-20"), "margin: 10px 20px;");
    assert_eq!(c("m10!"), "margin: 10px !important;");
    assert_eq!(c("m0"), "margin: 0;");
    assert_eq!(c("m-10"), "margin: -10px;");
    assert_eq!(c("m10e"), "margin: 10em;");
    assert_eq!(c("m10r"), "margin: 10rem;");
    assert_eq!(c("h100vh"), "height: 100vh;");
    assert_eq!(c("w45%"), "width: 45%;");
    assert_eq!(c("m:a"), "margin: auto;");
}

#[test]
fn css_snippets_from_data() {
    // Default values come from the snippet's first alternative.
    assert_eq!(c("d"), "display: block;");
    assert_eq!(c("ov"), "overflow: hidden;");
    assert_eq!(c("pos"), "position: relative;");
    assert_eq!(c("c"), "color: #000;");
    // Fields are kept in snippet mode, expanded in plain mode.
    assert_eq!(c("bd"), "border: 1px solid #000;");
    assert_eq!(cs("bd"), "border: ${1:1px} ${2:solid} ${3:#000};");
    assert_eq!(cs("c"), "color: ${1:#000};");
    // Raw snippets.
    assert_eq!(c("@m"), "@media screen {\n\t\n}");
    assert_eq!(cs("@m"), "@media ${1:screen} {\n\t${0}\n}");
    assert_eq!(c("cm"), "/*  */");
}

#[test]
fn css_values() {
    assert_eq!(c("d:ib"), "display: inline-block;");
    assert_eq!(c("d-b"), "display: block;");
    assert_eq!(c("d:n"), "display: none;");
    assert_eq!(c("pos:a"), "position: absolute;");
    assert_eq!(c("bxz:bb"), "box-sizing: border-box;");
    assert_eq!(c("jc:sb"), "justify-content: space-between;");
    assert_eq!(c("ta:c"), "text-align: center;");
    assert_eq!(c("fw:b"), "font-weight: bold;");
    assert_eq!(c("bgc:red"), "background-color: red;");
}

#[test]
fn css_colors_and_numbers() {
    assert_eq!(c("c#3"), "color: #333;");
    assert_eq!(c("c#f"), "color: #fff;");
    assert_eq!(c("bgc#ab"), "background-color: #aabb;");
    assert_eq!(c("c#fc0"), "color: #fc0;");
    assert_eq!(c("fz1.5"), "font-size: 1.5em;");
    assert_eq!(c("lh1.5"), "line-height: 1.5;");
    assert_eq!(c("op.5"), "opacity: .5;");
    assert_eq!(c("z"), "z-index: ;");
    assert_eq!(c("z10"), "z-index: 10;");
    assert_eq!(c("op.8!"), "opacity: .8 !important;");
}

#[test]
fn css_full_names_and_fuzzy() {
    assert_eq!(c("margin"), "margin: ;");
    assert_eq!(c("margin-top"), "margin-top: ;");
    assert_eq!(c("z-index"), "z-index: ;");
    assert_eq!(c("margin-top10"), "margin-top: 10px;");
    // Fuzzy matches resolve to the property's canonical (shortest-key) entry.
    assert_eq!(c("colo"), "color: #000;");
    assert_eq!(c("marg"), "margin: ;");
    assert_eq!(c("font-si"), "font-size: ;");
    assert_eq!(c("over"), "overflow: hidden;");
    // No match.
    assert!(expand("zzzzzz", Syntax::Css, &ExpandOptions::new(""), false, reg(), None).is_none());
}

#[test]
fn css_suggestions() {
    let opts = CssOptions::default();
    let sugg = css::suggestions("anim", true, reg(), &opts);
    assert!(!sugg.is_empty(), "no suggestions for `anim`");
    assert!(sugg.iter().all(|(k, _)| k.starts_with("anim")), "{sugg:?}");
    let sugg = css::suggestions("@", true, reg(), &opts);
    assert!(sugg.iter().any(|(k, _)| k == "@media"), "{sugg:?}");
    let sugg = css::suggestions("zzzz", true, reg(), &opts);
    assert!(sugg.is_empty(), "{sugg:?}");
}

#[test]
fn bem_transform() {
    let mut opts = ExpandOptions::new("");
    opts.bem_enabled = true;
    let expand_bem = |abbr: &str| {
        expand(abbr, Syntax::Markup { profile: Profile::Html }, &opts, false, reg(), None).unwrap()
    };
    // Existing BEM class names get the block added.
    assert_eq!(expand_bem("div.b_m"), r#"<div class="b b_m"></div>"#);
    // Modifier shorthand.
    assert_eq!(expand_bem("div.b_m1._m2"), r#"<div class="b b_m1 b_m2"></div>"#);
    assert_eq!(expand_bem("div.b>div._m"), "<div class=\"b\">\n\t<div class=\"b b_m\"></div>\n</div>");
    // Element shorthand (`-e` → block__e).
    assert_eq!(expand_bem("div.b>div.-e"), "<div class=\"b\">\n\t<div class=\"b__e\"></div>\n</div>");
    assert_eq!(expand_bem("div.b>div.-e>div.-e"), "<div class=\"b\">\n\t<div class=\"b__e\">\n\t\t<div class=\"b__e\"></div>\n\t</div>\n</div>");
    // Multiple classes after modifier/element.
    assert_eq!(expand_bem("div.b_m.c"), r#"<div class="b b_m c"></div>"#);
    assert_eq!(expand_bem("div.b>div._m.c"), "<div class=\"b\">\n\t<div class=\"b b_m c\"></div>\n</div>");
    // `--element` skips one ancestor level for the block lookup.
    assert_eq!(expand_bem("div.b1>div.b2>div.--e"), "<div class=\"b1\">\n\t<div class=\"b2\">\n\t\t<div class=\"b2__e\"></div>\n\t</div>\n</div>");
    assert_eq!(expand_bem("div.b1>div.b2>div.---e"), "<div class=\"b1\">\n\t<div class=\"b2\">\n\t\t<div class=\"b1__e\"></div>\n\t</div>\n</div>");
    // Class names with dashes / underscores.
    assert_eq!(expand_bem("div.b>div.-m1-m2"), "<div class=\"b\">\n\t<div class=\"b__m1-m2\"></div>\n</div>");
    assert_eq!(expand_bem("div.b_m_o"), r#"<div class="b b_m_o"></div>"#);
    // No BEM classes: unchanged.
    assert_eq!(expand_bem("div.foo"), r#"<div class="foo"></div>"#);
}

#[test]
fn bem_custom_separators() {
    let mut opts = ExpandOptions::new("");
    opts.bem_enabled = true;
    opts.bem_element = "-".into();
    opts.bem_modifier = "__".into();
    let out = expand("div.b>div.-e", Syntax::Markup { profile: Profile::Html }, &opts, false, reg(), None).unwrap();
    assert_eq!(out, "<div class=\"b\">\n\t<div class=\"b-e\"></div>\n</div>");
    let out = expand("div.b_m", Syntax::Markup { profile: Profile::Html }, &opts, false, reg(), None).unwrap();
    // With modifier separator `__`, `b_m` expands to `b b__m` (emmet behavior).
    assert_eq!(out, "<div class=\"b b__m\"></div>");
}

#[test]
fn label_preprocessor() {
    // label containing input: empty `for` and input `id` are dropped.
    assert_eq!(
        ms("label>input"),
        "<label><input type=\"${1:text}\">$0</label>"
    );
    assert_eq!(
        ms("label>inp"),
        "<label><input type=\"${1:text}\" name=\"${1}\">$0</label>"
    );
    // Sibling input keeps `id`; label keeps `for` (no input inside).
    assert_eq!(
        ms("label+inp"),
        "<label for=\"\"></label>\n<input type=\"${1:text}\" name=\"${1}\" id=\"${1}\">$0"
    );
    // Non-empty user id is kept inside label.
    let out = ms("label>input#my-id");
    assert!(out.contains("id=\"my-id\""), "{out}");
    // Nested label: input deep inside still triggers preprocessing.
    assert_eq!(
        ms("label>span>inp"),
        "<label><span><input type=\"${1:text}\" name=\"${1}\">$0</span></label>"
    );
}

#[test]
fn wrap_implicit_repeater_and_markers() {
    // Implicit repeater `*` takes the number of wrapped lines.
    assert_eq!(
        wrap("ul>li*", "one\ntwo"),
        "<ul>\n\t<li>one</li>\n\t<li>two</li>\n</ul>"
    );
    // `$#` marker per copy.
    assert_eq!(
        wrap("ul>li*2{$#}", "one\ntwo"),
        "<ul>\n\t<li>one</li>\n\t<li>two</li>\n</ul>"
    );
    assert_eq!(
        wrap("ul>li*{$#}", "one\ntwo"),
        "<ul>\n\t<li>one</li>\n\t<li>two</li>\n</ul>"
    );
    // Existing text is appended to (emmet's insertText).
    assert_eq!(wrap("div{Hello }", "world"), "<div>Hello world</div>");
    // `$` numbering within distributed copies.
    assert_eq!(
        wrap("ul>li*{$#}", "one\ntwo"),
        "<ul>\n\t<li>one</li>\n\t<li>two</li>\n</ul>"
    );
    // Single-line wrap still goes to the deepest element.
    assert_eq!(wrap("ul>li*", "only"), "<ul>\n\t<li>only</li>\n</ul>");
}

#[test]
fn unknown_variable_expands_to_name() {
    assert_eq!(m("div{${unknown}}"), "<div>unknown</div>");
    assert_eq!(m("div[title=${unknown}]"), r#"<div title="unknown"></div>"#);
}

#[test]
fn css_preferences() {
    let mut opts = ExpandOptions::new("");
    // Custom int/float units.
    opts.css.int_unit = "rem".into();
    opts.css.float_unit = "rem".into();
    let out = expand("m10", Syntax::Css, &opts, false, reg(), None).unwrap();
    assert_eq!(out, "margin: 10rem;");
    let out = expand("fz1.5", Syntax::Css, &opts, false, reg(), None).unwrap();
    assert_eq!(out, "font-size: 1.5rem;");
    // Custom unitless property.
    opts.css.unitless.push("margin".into());
    let out = expand("m10", Syntax::Css, &opts, false, reg(), None).unwrap();
    assert_eq!(out, "margin: 10;");
    // Custom unit alias.
    opts.css.unit_aliases.insert("q".into(), "vmin".into());
    let out = expand("w10q", Syntax::Css, &opts, false, reg(), None).unwrap();
    assert_eq!(out, "width: 10vmin;");
    // Custom keywords.
    opts.css.keywords.push("revert-layer".into());
    let out = expand("c:rl", Syntax::Css, &opts, false, reg(), None).unwrap();
    assert_eq!(out, "color: revert-layer;");
}
