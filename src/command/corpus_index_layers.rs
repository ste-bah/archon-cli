//! `corpus-index clear-layers --doc <id>` (v1.23): one document's paragraph, element, element-part and
//! block-size rows and its figure-placement row (archon_knowledge::layers); `docs delete` does not reach the first three.
use anyhow::{Result, anyhow, bail};
use archon_knowledge::layers::{self, LayerCounts};

use super::corpus_index::open_db;

/// `corpus-index clear-layers --doc <id>`.
pub(crate) fn clear_layers(doc: String) -> Result<()> {
    let (db, dbp) = open_db()?;
    let n = layers::clear_document(&db, Some(&dbp), &doc).map_err(|e| anyhow!("{e}"))?;
    println!("{}", outcome(&doc, &n)?);
    Ok(())
}

/// What the command prints for the removed counts; with none, its error.
fn outcome(doc: &str, n: &LayerCounts) -> Result<String> {
    if n.total() == 0 {
        bail!(
            "clear-layers: {doc} had no paragraph, element, element-part, block-size or figure-placement rows — nothing to clear is not a success"
        );
    }
    Ok(format!(
        "clear-layers: {doc}: removed {} paragraph(s), {} element(s), {} element part(s), {} block size(s), {} figure placement row(s)",
        n.paragraphs, n.elements, n.element_parts, n.block_sizes, n.figure_placements
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_layers_says_how_many_rows_of_every_relation_went() {
        // The placements row was counted in the total and left out of both messages.
        let n = LayerCounts {
            paragraphs: 5,
            elements: 4,
            element_parts: 3,
            block_sizes: 2,
            figure_placements: 1,
        };
        assert_eq!(
            outcome("doc-a", &n).unwrap(),
            "clear-layers: doc-a: removed 5 paragraph(s), 4 element(s), 3 element part(s), \
             2 block size(s), 1 figure placement row(s)"
        );
        let none = outcome("doc-a", &LayerCounts::default()).unwrap_err();
        assert!(none.to_string().contains("figure-placement"), "{none}");
    }
}
