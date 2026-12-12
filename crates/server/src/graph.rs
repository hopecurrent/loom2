//! `stol graph`: print a weave as Mermaid, DOT or SVG, to be read by a
//! person (item 24.17).
//!
//! The drawing is made by [`stol_tools::graph`], in this process, from the
//! weave alone; this file reads the weave, says its faults as `stol check`
//! says them, and lays the DOT out as SVG inside the binary.

use std::io::{Read, Write};

use clap::ValueEnum;
use stol_engine::define::Weave;
use stol_tools::graph::Drawing;

use crate::check::print_said;

/// What `stol graph` writes the drawing in (decision 0026).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// Mermaid's stateDiagram-v2.
    Mermaid,
    /// Graphviz DOT.
    Dot,
    /// SVG, laid out from the DOT inside the binary.
    Svg,
}

/// `stol graph <weave>`: read the weave, from `stdin` when it is `-`, print
/// it to `out` in `format`, and return 0, every state and every way out
/// drawn. A weave with faults, or that is not one, prints each fault to
/// `err` as [`crate::check::check`] prints it to its `out`,
/// `<weave>:<line>:<column>: <message>`, the weave `-` when read from
/// stdin, and returns 1; its warnings are not printed and do not stop the
/// drawing. One that cannot be read returns 2, with the reason on `err`,
/// for "has faults" and "could not be read" are not the same answer.
pub fn draw(
    weave: &str,
    format: Format,
    stdin: impl Read,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    let text = if weave == "-" {
        std::io::read_to_string(stdin)
    } else {
        std::fs::read_to_string(weave)
    };
    let text = match text {
        Ok(text) => text,
        Err(error) => {
            // Nowhere is left to say that stderr could not be written.
            let _ = writeln!(err, "stol: {weave}: {error}");
            return 2;
        }
    };
    let faults = stol_tools::check::check(&text);
    if !faults.is_empty() {
        print_said(err, weave, &faults, &[]);
        return 1;
    }
    let drawn = Weave::from_json(&text)
        .ok()
        .and_then(|weave| Drawing::of(&weave).ok())
        .map(|drawing| match format {
            Format::Mermaid => Ok(drawing.mermaid()),
            Format::Dot => Ok(drawing.dot()),
            Format::Svg => svg(&drawing.dot()),
        });
    let Some(Ok(drawing)) = drawn else {
        // Uncovered: `check` read and built the weave as these do, and
        // found no fault; and `svg`'s fault is not reached by a weave.
        let _ = writeln!(err, "{weave}: the weave could not be drawn");
        return 1;
    };
    // A reader that has gone, as `head` goes, is not a fault of the weave.
    let _ = write!(out, "{drawing}");
    0
}

/// The DOT `dot` laid out and drawn as SVG by `layout-rs`, inside the
/// binary: no program outside it and nothing from the network. `stol
/// dash` draws each stol's weave with it too.
pub fn svg(dot: &str) -> Result<String, String> {
    let parsed = layout::gv::DotParser::new(dot)
        .process()
        // The engine writes only DOT that parses: only a test reaches here.
        .map_err(|error| format!("the drawing could not be laid out: {error}"))?;
    let mut builder = layout::gv::GraphBuilder::new();
    builder.visit_graph(&parsed);
    let mut graph = builder.get();
    let mut writer = layout::backends::svg::SVGWriter::new();
    graph.do_it(false, false, false, &mut writer);
    Ok(styles_sorted(&writer.finalize()))
}

/// `svg` with the lines of its `<style>` sorted. `layout-rs` writes its
/// font styles in a hash map's order, which changes from run to run;
/// sorted, a weave is drawn the same every time.
fn styles_sorted(svg: &str) -> String {
    let Some((head, rest)) = svg.split_once("<style>\n") else {
        // `layout-rs` always writes a `<style>`: only a test reaches here.
        return svg.to_string();
    };
    let Some((styles, tail)) = rest.split_once("</style>") else {
        // And always closes it: only a test reaches here.
        return svg.to_string();
    };
    let mut lines: Vec<&str> = styles.lines().collect();
    lines.sort_unstable();
    format!("{head}<style>\n{}\n</style>{tail}", lines.join("\n"))
}

#[cfg(test)]
mod tests;
