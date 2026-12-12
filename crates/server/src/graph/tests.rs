//! `stol graph` called in this process, handed its reader and writers.

use super::*;

/// The dev example, by the path of its file from this crate's directory,
/// where a test runs.
const DEV: &str = "../../examples/weaves/dev.stol.json";

/// What the dev example is drawn as.
const DEV_DRAWN: &str = include_str!("../../../engine/tests/fixtures/dev.mmd");

/// What `draw` printed to stdout and stderr, and the status it returned.
fn drawn(weave: &str, format: Format, stdin: &str) -> (u8, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let status = draw(weave, format, stdin.as_bytes(), &mut out, &mut err);
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
    (status, text(out), text(err))
}

/// Decision 0026, item 24.4: the dev example is drawn as Mermaid, exactly
/// as the drawing is written, with nothing on stderr and status 0; read
/// from stdin as `-`, it is drawn the same.
#[test]
fn graph_0026_24_4_draws_the_dev_example() -> Result<(), std::io::Error> {
    let expected = (0, DEV_DRAWN.to_string(), String::new());
    assert_eq!(drawn(DEV, Format::Mermaid, ""), expected);
    let text = std::fs::read_to_string(DEV)?;
    assert_eq!(drawn("-", Format::Mermaid, &text), expected);
    Ok(())
}

/// Decision 0026, items 24.5 and 24.17: `--format dot` writes DOT, and
/// `--format svg` an `svg` element, the same on every call.
#[test]
fn graph_0026_24_5_draws_dot_and_svg() {
    let (status, dot, err) = drawn(DEV, Format::Dot, "");
    assert_eq!((status, err.as_str()), (0, ""));
    assert!(dot.starts_with("digraph"), "{dot}");

    let (status, svg, err) = drawn(DEV, Format::Svg, "");
    assert_eq!((status, err.as_str()), (0, ""));
    assert!(svg.contains("<svg"), "{svg}");
    assert_eq!(drawn(DEV, Format::Svg, "").1, svg);
}

/// Decision 0026, items 24.4 and 25.4: a weave with faults is not drawn:
/// each fault goes to stderr as `stol check` says it, the weave `-` when
/// read from stdin, and the status is 1.
#[test]
fn graph_0026_25_4_a_weave_with_faults_is_not_drawn() {
    let (status, out, err) = drawn("-", Format::Mermaid, "{");
    assert_eq!((status, out.as_str()), (1, ""));
    assert!(err.starts_with("-:1:"), "{err}");
}

/// Decision 0026, item 24.4: a weave that cannot be read is status 2, with
/// the reason on stderr and nothing on stdout.
#[test]
fn graph_0026_24_4_a_weave_that_cannot_be_read_is_status_2() {
    let (status, out, err) = drawn("no/such/weave.json", Format::Mermaid, "");
    assert_eq!((status, out.as_str()), (2, ""));
    assert!(err.starts_with("stol: no/such/weave.json: "), "{err}");
}

/// Item 24.17: the lines of an SVG's `<style>` are sorted, and an SVG
/// with no `<style>`, or one never closed, is left as it is.
#[test]
fn graph_24_17_sorts_the_styles_and_leaves_an_svg_without() {
    let sorted = styles_sorted("<svg><style>\nb\na\n</style></svg>");
    assert_eq!(sorted, "<svg><style>\na\nb\n</style></svg>");
    assert_eq!(styles_sorted("<svg/>"), "<svg/>");
    let open = "<svg><style>\nb\na\n";
    assert_eq!(styles_sorted(open), open);
}

/// Item 24.17: DOT that does not parse is not laid out, and says so. The
/// engine writes none, so only a test hands `svg` such DOT.
#[test]
fn graph_24_17_dot_that_does_not_parse_is_not_laid_out() {
    let laid = svg("digraph {");
    assert!(
        laid.as_ref()
            .is_err_and(|error| error.starts_with("the drawing could not be laid out: ")),
        "{laid:?}"
    );
}
