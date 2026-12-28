//! Tests of a quote copied around a display equation is exact, with the equation rows
//! it steps over named; a quote that holds the equation's text, or differs, keeps its own
//! verdict. The documents are stored the way an ingest stores them (the block chunker, the
//! block rows and page breaks it writes) and the sentence layer is built from them.

use archon_ingest_ext::chunk::{Block, BlockType, TARGET_MAX};

use super::*;
use crate::block_chunking::{COORD_PDF_NATIVE, persist_block_chunks};
use crate::quote_verify::quote_verify_tests::test_db;
use crate::quote_verify::{QuoteFragment, find_fragment_bboxes};

fn block(block_type: BlockType, page: u32, bbox: [f32; 4], text: &str) -> Block {
    Block {
        block_type,
        text: text.to_string(),
        bbox,
        page,
    }
}

/// `blocks` stored as ingest stores them, with the sentence layer built over them.
fn ingest(db: &DbInstance, doc: &str, blocks: &[Block]) -> Vec<ChunkArtifact> {
    let artifact = format!("ocr-{doc}");
    let (chunks, _) = persist_block_chunks(
        db,
        doc,
        &artifact,
        "ocr_text",
        blocks,
        COORD_PDF_NATIVE,
        false,
    )
    .unwrap();
    crate::sentence_index::rebuild_document(db, doc).unwrap();
    chunks
}

fn locate(db: &DbInstance, doc: &str, quote: &str) -> Option<QuoteLocation> {
    find_fragment_bboxes(db, doc, quote).unwrap()
}

/// The stored text a fragment's offsets select.
fn text_of<'a>(chunks: &'a [ChunkArtifact], f: &QuoteFragment) -> &'a str {
    let c = chunks.iter().find(|c| c.chunk_id == f.chunk_id).unwrap();
    &c.content[f.byte_start.expect("offsets")..f.byte_end.expect("offsets")]
}

fn texts<'a>(chunks: &'a [ChunkArtifact], loc: &QuoteLocation) -> Vec<&'a str> {
    loc.fragments.iter().map(|f| text_of(chunks, f)).collect()
}

fn not_exact(loc: &Option<QuoteLocation>) -> bool {
    loc.as_ref()
        .is_none_or(|l| l.match_kind == MatchKind::Fuzzy && l.steps_over.is_empty())
}

// A page written for the test: 'Thus,' ends a row, three equation rows follow, 'The equivalence …' opens
// the next row. Chen 2022 p19 is not laid out so: see `chen_p19_as_a_store_holds_it` below. (45)'s LaTeX
// and box are Chen's, as a store holds them; (43) and (44) are made up. DRAW, the last word of one column
// and a row of the other as pdftotext joins them, is a real quote around three equations on this page.
const BEFORE: &str = "The decomposed kernel approaches the calibrated kernel as the number of \
                      training subjects grows. Thus,";
const EQ43: &str = r"\hat{\mathcal{K}}_{\mathrm{dec}}=\mathbf{W}_{t}^{\top}\left(\mathbf{W}_{c}\mathbf{W}_{c}^{\top}+\lambda\mathbf{I}\right)^{-1}\mathbf{W}_{t} \tag{43}";
const EQ44: &str = r"=\mathbf{W}_{t}^{\top}\mathbf{W}_{t}-\mathbf{W}_{t}^{\top}\mathbf{W}_{c}\left(\lambda\mathbf{I}+\mathbf{W}_{c}^{\top}\mathbf{W}_{c}\right)^{-1}\mathbf{W}_{c}^{\top}\mathbf{W}_{t} \tag{44}";
const EQ45: &str = r"=\mathcal{K}_{\mathrm{cal}}. \tag{45}";
const AFTER: &str = "The equivalence between the first and second lines can be obtained by the \
                     Woodbury matrix identity. The bound follows.";
const AFTER_1: &str = "The equivalence between the first and second lines can be obtained by \
                       the Woodbury matrix identity.";
const DRAW: &str = "Thus,  The equivalence between the first and second lines can be obtained by \
                    the Woodbury matrix identity.";
const B_BEFORE: [f32; 4] = [47.88, 96.2, 300.0, 117.9];
const B_EQ43: [f32; 4] = [62.14, 121.4, 300.0, 146.3];
const B_EQ44: [f32; 4] = [72.91, 149.0, 300.0, 174.8];
const B_EQ45: [f32; 4] = [72.91, 177.5, 300.0, 197.04];
const B_AFTER: [f32; 4] = [47.88, 200.3, 300.0, 233.6];

fn three_equations() -> Vec<Block> {
    vec![
        block(BlockType::Text, 19, B_BEFORE, BEFORE),
        block(BlockType::Equation, 19, B_EQ43, EQ43),
        block(BlockType::Equation, 19, B_EQ44, EQ44),
        block(BlockType::Equation, 19, B_EQ45, EQ45),
        block(BlockType::Text, 19, B_AFTER, AFTER),
    ]
}

#[test]
fn thus_and_the_equivalence_step_over_three_equations() {
    let db = test_db();
    let chunks = ingest(&db, "chen", &three_equations());
    assert_eq!(chunks.len(), 1);
    let loc = locate(&db, "chen", DRAW).expect("located");
    // before fuzzy, no offsets
    assert_eq!(loc.match_kind, MatchKind::Exact);
    assert!((loc.similarity - 1.0).abs() < 1e-9);
    // one fragment per prose piece, each slicing text that is in the quote
    assert_eq!(texts(&chunks, &loc), ["Thus,", AFTER_1]);
    assert_eq!(loc.source_span, format!("Thus,\n{AFTER_1}"));
    // each piece has its page and its own sentence box; no box reaches the equations
    for f in &loc.fragments {
        assert_eq!((f.page, f.page_basis), (19, "offsets"));
        assert_eq!(f.chunk_id, chunks[0].chunk_id);
    }
    assert_eq!(loc.fragments[0].tight_bbox, Some(B_BEFORE));
    assert_eq!(loc.fragments[1].tight_bbox, Some(B_AFTER));
    assert_eq!((loc.page_start, loc.page_end), (19, 19));
    // the equation rows stepped over, named: (43)-(45), their rows, boxes and LaTeX
    let numbers: Vec<Vec<String>> = loc.steps_over.iter().map(|e| e.tags.clone()).collect();
    assert_eq!(numbers, [vec!["43"], vec!["44"], vec!["45"]]);
    let boxes: Vec<[f32; 4]> = loc.steps_over.iter().map(|e| e.bbox).collect();
    assert_eq!(boxes, [B_EQ43, B_EQ44, B_EQ45]);
    let rows: Vec<u32> = loc.steps_over.iter().map(|e| e.block_idx).collect();
    assert_eq!(rows, [1, 2, 3]);
    for (e, latex) in loc.steps_over.iter().zip([EQ43, EQ44, EQ45]) {
        assert_eq!(
            (e.page, e.chunk_id.as_str()),
            (19, chunks[0].chunk_id.as_str())
        );
        assert_eq!(e.latex, latex);
        assert_eq!(&chunks[0].content[e.byte_start..e.byte_end], latex);
        for f in &loc.fragments {
            let (s, t) = (f.byte_start.unwrap(), f.byte_end.unwrap());
            assert!(
                t <= e.byte_start || e.byte_end <= s,
                "no fragment holds an equation"
            );
        }
    }
}

// Chen 2022 p19 as a store holds it (text and boxes of the page's rows 3-7 and
// 32-34, rows 8-31 left out). Left column: '… we obtain' (row 3), (43)-(45) (rows 4-6), 'The
// equivalence …' (row 7). Right column: '… Thus,' (row 32), (57) (row 33), 'where …' (row 34).
const P19: [(BlockType, [f32; 4], &str); 8] = [
    (
        BlockType::Text,
        [47.88, 110.7, 292.62, 123.99],
        "Substituting into Eq. (5) and using Wt> Wc = 0 , we obtain",
    ),
    (
        BlockType::Equation,
        [56.18, 123.6, 300.0, 157.86],
        r"\mathcal{K}_{\overline{\text{cal}}} = \Sigma_t W_t^{\top} \left( \sigma_v^{-2} \left[ \mathrm{I} - \mathrm{W}_t (\sigma_v^2 \Sigma_t^{-1} + \mathrm{W}_t^{\top} \mathrm{W}_t)^{-1} \mathrm{W}_t^{\top} \right] \right) \tag{43}",
    ),
    (
        BlockType::Equation,
        [77.1, 161.92, 300.0, 178.51],
        r"= \Sigma_t W_t^{\top} \left( \Sigma_v + W_t \Sigma_t W_t^{\top} \right)^{-1} \tag{44}",
    ),
    (BlockType::Equation, [72.91, 178.51, 300.0, 197.04], EQ45),
    (BlockType::Text, [47.88, 197.74, 300.0, 220.93], AFTER_1),
    (
        BlockType::Text,
        [312.0, 144.37, 564.12, 191.23],
        "The limiting values of K̂dec and K̂dec differ by ∆K̂, which goes to zero as J tr → ∞, since bi and ci are independent with zero-mean. Note that K̂ only depends on the training set and is a constant when during testing. Thus,",
    ),
    (
        BlockType::Equation,
        [326.92, 200.7, 564.12, 344.93],
        r"\begin{aligned} \lim_{J_{\text{tr}}\to\infty} \text{MSE}_{\overline{\text{cal}}}(\hat{\mathcal{K}}_{\overline{\text{dec}}}) - \lim_{J_{\text{tr}}\to\infty} \text{MSE}_{\overline{\text{cal}}}(\hat{\mathcal{K}}_{\text{dec}}) & \\ &= \mathrm{E}\Big[||g_{i,j} - \mathcal{K}_{\text{cal}}X_{i,j} - \Delta\hat{\mathcal{K}}X_{i,j}||_2^2 \\ &\quad - ||g_{i,j} - \mathcal{K}_{\text{cal}}X_{i,j}||_2^2\Big] \\ &= \operatorname{tr}\Big\{ \mathrm{E}\Big[ - (g_{i,j} - \mathcal{K}_{\text{cal}}X_{i,j})X_{i,j}^{\top}\Delta\hat{\mathcal{K}}^{\top} \\ &\quad - \Delta\hat{\mathcal{K}}^{\top}X_{i,j}(g_{i,j} - \mathcal{K}_{\text{cal}}X_{i,j})^{\top} \\ &\quad + \Delta\hat{\mathcal{K}}X_{i,j}X_{i,j}^{\top}\Delta\hat{\mathcal{K}}\Big]\Big\} \\ &= \operatorname{tr}\Big\{ \Delta\hat{\mathcal{K}}\Sigma_X\Delta\hat{\mathcal{K}}^{\top}\Big\}, \end{aligned} \tag{57}",
    ),
    (
        BlockType::Text,
        [312.0, 344.93, 564.12, 380.23],
        "where the last equality holds by noting that Kcal is the optimal estimator of gi,j for Xi,j , which implies that the estimation error is orthogonal to the data Xi,j . Since the autocorre-",
    ),
];

#[test]
fn chen_p19_as_a_store_holds_it() {
    let db = test_db();
    let blocks: Vec<Block> = P19.iter().map(|&(t, b, s)| block(t, 19, b, s)).collect();
    let chunks = ingest(&db, "p19", &blocks);
    assert_eq!(chunks.len(), 1);
    // the quote a reader copies around (43)-(45): exact, one fragment per row, (43)-(45) named
    let quote = format!("{} {AFTER_1}", P19[0].2);
    let loc = locate(&db, "p19", &quote).expect("located");
    assert_eq!(loc.match_kind, MatchKind::Exact);
    assert_eq!(texts(&chunks, &loc), [P19[0].2, AFTER_1]);
    assert_eq!(loc.source_span, format!("{}\n{AFTER_1}", P19[0].2));
    let tight: Vec<Option<[f32; 4]>> = loc.fragments.iter().map(|f| f.tight_bbox).collect();
    assert_eq!(tight, [Some(P19[0].1), Some(P19[4].1)]);
    let named: Vec<(u32, Vec<String>, [f32; 4])> = loc
        .steps_over
        .iter()
        .map(|e| (e.block_idx, e.tags.clone(), e.bbox))
        .collect();
    let want = |i: usize, t: &str| (i as u32, vec![t.to_string()], P19[i].1);
    assert_eq!(named, [want(1, "43"), want(2, "44"), want(3, "45")]);
    // Verified, but a kind of its own, worded with the rows it steps over
    assert_eq!(loc.verdict(), Verdict::Stepped);
    let label = "exact, stepping over (43), (44), (45) on p19";
    assert_eq!(loc.verdict_label(), label);
    // DRAW joins row 32's last word to row 7 because pdftotext prints the two columns side
    // by side: in the store they are not neighbours, so it is no step and stays fuzzy
    assert!(not_exact(&locate(&db, "p19", DRAW)));
    // row 32's 'Thus,' does stand before an equation: (57)
    let loc = locate(
        &db,
        "p19",
        "is a constant when during testing. Thus, where the last equality",
    )
    .expect("located");
    assert_eq!(loc.match_kind, MatchKind::Exact);
    let tags: Vec<Vec<String>> = loc.steps_over.iter().map(|e| e.tags.clone()).collect();
    assert_eq!(tags, [vec!["57"]]);
}

#[test]
fn a_quote_holding_the_equation_text_keeps_its_own_verdict() {
    let db = test_db();
    let chunks = ingest(&db, "chen", &three_equations());
    // the LaTeX as stored: found as the text reads, nothing stepped over
    let latex = format!("Thus, {EQ43} {EQ44} {EQ45} The equivalence between the first");
    let loc = locate(&db, "chen", &latex).expect("located");
    assert_eq!(loc.match_kind, MatchKind::Exact);
    assert!(loc.steps_over.is_empty());
    assert_eq!(
        (loc.verdict(), loc.verdict_label()),
        (Verdict::Exact, "exact".into())
    );
    assert_eq!(loc.fragments.len(), 1);
    assert!(text_of(&chunks, &loc.fragments[0]).contains(EQ44));
    // the printed symbols (pdftotext's reading of the display) are not the stored text
    let printed = "Thus, K̂dec = Wt⊤ (Wc Wc⊤ + λI)−1 Wt (43) = Kcal . (45) The equivalence between the \
                   first and second lines can be obtained by the Woodbury matrix identity.";
    let loc = locate(&db, "chen", printed);
    assert!(not_exact(&loc), "{loc:?}");
    // a part of the LaTeX ((45) alone): in neither reading
    let part = format!("Thus, {EQ45} The equivalence between the first and second lines");
    let loc = locate(&db, "chen", &part);
    assert!(not_exact(&loc), "{loc:?}");
}

#[test]
fn words_that_differ_around_the_equation_stay_fuzzy() {
    let db = test_db();
    ingest(&db, "chen", &three_equations());
    let quote = "Thus, The equivalence between the first and third lines can be obtained by the \
                 Woodbury matrix identity.";
    let loc = locate(&db, "chen", quote).expect("fuzzy located");
    assert_eq!(loc.match_kind, MatchKind::Fuzzy);
    assert!(loc.similarity < 1.0);
    assert!(loc.steps_over.is_empty());
    assert_eq!(
        (loc.verdict(), loc.verdict_label()),
        (Verdict::Fuzzy, "fuzzy".into())
    );
    assert_eq!(loc.fragments[0].byte_start, None, "no offsets invented");
}

#[test]
fn a_quote_on_one_side_of_the_equation_is_found_as_before() {
    let db = test_db();
    let chunks = ingest(&db, "chen", &three_equations());
    let content = &chunks[0].content;
    let first = "The decomposed kernel approaches the calibrated kernel as the number of training \
                 subjects grows.";
    for q in [first, AFTER_1] {
        let loc = locate(&db, "chen", q).expect("located");
        assert_eq!(loc.match_kind, MatchKind::Exact);
        assert!(loc.steps_over.is_empty());
        assert_eq!(texts(&chunks, &loc), [q]);
        let s = content.find(q).unwrap();
        let f = &loc.fragments[0];
        assert_eq!((f.byte_start, f.byte_end), (Some(s), Some(s + q.len())));
        assert_eq!(loc.source_span, q);
    }
}

#[test]
fn an_equation_at_the_foot_of_a_page_leaves_each_fragment_on_its_own_page() {
    let db = test_db();
    let blocks = vec![
        block(BlockType::Text, 19, [47.88, 688.0, 300.0, 711.2], BEFORE),
        block(BlockType::Equation, 19, [72.91, 714.0, 300.0, 738.5], EQ45),
        block(BlockType::Text, 20, [47.88, 62.0, 300.0, 95.4], AFTER),
    ];
    let chunks = ingest(&db, "foot", &blocks);
    assert_eq!(chunks.len(), 1, "one chunk across the page break");
    let loc = locate(&db, "foot", DRAW).expect("located");
    assert_eq!(loc.match_kind, MatchKind::Exact);
    assert_eq!(texts(&chunks, &loc), ["Thus,", AFTER_1]);
    let pages: Vec<(u32, &str)> = loc
        .fragments
        .iter()
        .map(|f| (f.page, f.page_basis))
        .collect();
    assert_eq!(pages, [(19, "offsets"), (20, "offsets")]);
    assert_eq!((loc.page_start, loc.page_end), (19, 20));
    assert_eq!(loc.verdict_label(), "exact, stepping over (45) on p19");
    assert_eq!(loc.fragments[0].tight_bbox, Some(blocks[0].bbox));
    assert_eq!(loc.fragments[1].tight_bbox, Some(blocks[2].bbox));
    assert_eq!(loc.steps_over.len(), 1);
    assert_eq!(
        (loc.steps_over[0].page, loc.steps_over[0].bbox),
        (19, blocks[1].bbox)
    );
}

#[test]
fn a_quote_spanning_two_equations_has_a_fragment_for_each_prose_piece() {
    let db = test_db();
    let (a, b, c) = (
        "The gaze loss is defined as",
        "where N is the number of samples and the prediction is",
        "for the face image of the i-th sample.",
    );
    let eq1 = r"\mathcal{L}_{g}=\frac{1}{N}\sum_{i=1}^{N}\left\lVert\mathbf{g}_{i}-\hat{\mathbf{g}}_{i}\right\rVert_{2} \tag{1}";
    let eq2 = r"\hat{\mathbf{g}}_{i}=f_{\theta}(\mathbf{I}_{i}) \tag{2}";
    let chunks = ingest(
        &db,
        "two",
        &[
            block(BlockType::Text, 5, [47.9, 400.0, 300.0, 411.0], a),
            block(BlockType::Equation, 5, [80.0, 414.0, 300.0, 440.0], eq1),
            block(BlockType::Text, 5, [47.9, 443.0, 300.0, 466.0], b),
            block(BlockType::Equation, 5, [80.0, 469.0, 300.0, 482.0], eq2),
            block(BlockType::Text, 5, [47.9, 485.0, 300.0, 496.0], c),
        ],
    );
    let quote = format!("{a} {b} {c}");
    let loc = locate(&db, "two", &quote).expect("located");
    assert_eq!(loc.match_kind, MatchKind::Exact);
    assert_eq!(texts(&chunks, &loc), [a, b, c]);
    assert_eq!(loc.source_span, format!("{a}\n{b}\n{c}"));
    let numbers: Vec<Vec<String>> = loc.steps_over.iter().map(|e| e.tags.clone()).collect();
    assert_eq!(numbers, [vec!["1"], vec!["2"]]);
}

#[test]
fn a_table_or_a_caption_between_the_prose_is_never_stepped_over() {
    let db = test_db();
    let (t1, t2, t3, t4) = (
        "The error of each method on the three datasets is listed below.",
        "Our method has the lowest error on every dataset.",
        "These results show that calibration reduces the error.",
        "is the mean over the test subjects.",
    );
    let eq = r"\bar{e}=\frac{1}{S}\sum_{s=1}^{S}e_{s} \tag{7}";
    ingest(
        &db,
        "tab",
        &[
            block(BlockType::Text, 7, [47.9, 100.0, 300.0, 111.0], t1),
            block(
                BlockType::Table,
                7,
                [47.9, 114.0, 300.0, 180.0],
                "Method | Error\nOurs | 3.1",
            ),
            block(BlockType::Text, 7, [47.9, 183.0, 300.0, 194.0], t2),
            block(
                BlockType::Caption,
                7,
                [47.9, 197.0, 300.0, 208.0],
                "Fig. 3: Error per dataset.",
            ),
            block(BlockType::Text, 7, [47.9, 211.0, 300.0, 222.0], t3),
            block(BlockType::Equation, 7, [80.0, 225.0, 300.0, 250.0], eq),
            block(BlockType::Text, 7, [47.9, 253.0, 300.0, 264.0], t4),
        ],
    );
    // around the table, around the caption: no step
    assert!(not_exact(&locate(&db, "tab", &format!("{t1} {t2}"))));
    assert!(not_exact(&locate(&db, "tab", &format!("{t2} {t3}"))));
    // the same document's equation row is stepped over: the step ran and left the others alone
    let loc = locate(&db, "tab", &format!("{t3} {t4}")).expect("located");
    assert_eq!(loc.match_kind, MatchKind::Exact);
    assert_eq!(loc.steps_over.len(), 1);
    assert_eq!(loc.steps_over[0].tags, ["7"]);
}

#[test]
fn the_step_crosses_a_chunk_boundary() {
    let db = test_db();
    // The chunker closes a chunk before a block that would take it past TARGET_MAX tokens
    // (chars / 4): the equation ends the first chunk and 'The equivalence …' opens the second.
    let sentence = "Gaze was recorded at sixty hertz. ";
    let before = format!(
        "{}Thus,",
        sentence.repeat((4 * TARGET_MAX - 100) / sentence.len())
    );
    let chunks = ingest(
        &db,
        "cross",
        &[
            block(BlockType::Text, 19, B_BEFORE, &before),
            block(BlockType::Equation, 19, B_EQ45, EQ45),
            block(BlockType::Text, 19, B_AFTER, AFTER),
        ],
    );
    assert_eq!(chunks.len(), 2, "precondition: two chunks");
    assert!(chunks[0].content.ends_with(EQ45) && chunks[1].content == AFTER);
    let loc = locate(&db, "cross", DRAW).expect("located");
    assert_eq!(loc.match_kind, MatchKind::Exact);
    assert_eq!(texts(&chunks, &loc), ["Thus,", AFTER_1]);
    let ids: Vec<&str> = loc.fragments.iter().map(|f| f.chunk_id.as_str()).collect();
    assert_eq!(
        ids,
        [chunks[0].chunk_id.as_str(), chunks[1].chunk_id.as_str()]
    );
    assert_eq!(loc.fragments[1].byte_start, Some(0));
    assert_eq!(loc.steps_over.len(), 1);
    assert_eq!(loc.steps_over[0].chunk_id, chunks[0].chunk_id);
    assert_eq!(loc.source_span, format!("Thus,\n{AFTER_1}"));
}

#[test]
fn a_word_space_after_a_zero_width_space_is_kept_when_stepping_too() {
    // The second reading of zero-width characters, with the equation left out: 'SART\u{200B} task' is a word space.
    let db = test_db();
    let before = "Participants performed the SART\u{200B} task, in which";
    let chunks = ingest(
        &db,
        "zw",
        &[
            block(BlockType::Text, 2, [47.9, 300.0, 300.0, 311.0], before),
            block(
                BlockType::Equation,
                2,
                [80.0, 314.0, 300.0, 330.0],
                r"r_{t}=s_{t}+n_{t} \tag{3}",
            ),
            block(
                BlockType::Text,
                2,
                [47.9, 333.0, 300.0, 344.0],
                "is the response at trial t.",
            ),
        ],
    );
    let loc = locate(
        &db,
        "zw",
        "performed the SART task, in which is the response at trial t",
    )
    .expect("located");
    assert_eq!(loc.match_kind, MatchKind::Exact);
    assert_eq!(
        texts(&chunks, &loc),
        [
            "performed the SART\u{200B} task, in which",
            "is the response at trial t"
        ]
    );
    assert_eq!(loc.steps_over[0].tags, ["3"]);
}

#[test]
fn tags_are_the_equation_numbers_in_the_latex() {
    assert_eq!(tags(EQ45), ["45"]);
    let aligned = r"\begin{aligned} a&=b \tag{51}\\ c&=d \tag{52} \end{aligned}";
    assert_eq!(tags(aligned), ["51", "52"]);
    assert_eq!(tags(r"x \tag*{A.3}"), ["A.3"]);
    assert_eq!(tags(r"y \tag{\text{3a}}"), [r"\text{3a}"]);
    assert!(tags("x=y").is_empty());
    assert!(tags(r"\tagged \tag{").is_empty(), "no argument, no tag");
}

#[test]
fn a_match_as_the_text_reads_ranks_before_one_that_steps_over_an_equation() {
    let loc = |kind: MatchKind, page: u32, stepped: bool| QuoteLocation {
        document_id: format!("d{page}"),
        source_path: String::new(),
        page_start: page,
        page_end: page,
        similarity: if kind == MatchKind::Exact { 1.0 } else { 0.9 },
        match_kind: kind,
        source_span: String::new(),
        fragments: Vec::new(),
        steps_over: if stepped {
            vec![SteppedEquation {
                chunk_id: "c".into(),
                block_idx: 1,
                byte_start: 0,
                byte_end: 1,
                page,
                bbox: [0.0; 4],
                latex: "x".into(),
                tags: Vec::new(),
            }]
        } else {
            Vec::new()
        },
    };
    let mut locs = [
        loc(MatchKind::Fuzzy, 1, false),
        loc(MatchKind::Exact, 2, true),
        loc(MatchKind::Exact, 9, false),
    ];
    locs.sort_by(crate::quote_verify::rank);
    let order: Vec<&str> = locs.iter().map(|l| l.document_id.as_str()).collect();
    assert_eq!(order, ["d9", "d2", "d1"]);
}
