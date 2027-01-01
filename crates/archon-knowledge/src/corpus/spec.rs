//! Column specs of the corpus relations: the single source of truth for import and
//! validation. Re-exported from `corpus`, so every path callers use is unchanged.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColTy {
    Str,
    Int,
    Bool,
    /// A String column that must hold VALID JSON (import validates parseability).
    Json,
}

pub struct RelationSpec {
    pub relation: &'static str,
    pub key: &'static str,
    /// Every column in :put order, key first.
    pub columns: &'static [(&'static str, ColTy)],
    /// Non-key columns that must be non-empty strings on import.
    pub required: &'static [&'static str],
}

pub const SPEC_SOURCES: RelationSpec = RelationSpec {
    relation: "corpus_sources",
    key: "source_id",
    columns: &[
        ("source_id", ColTy::Str),
        ("doc_id", ColTy::Str),
        ("archon_document_id", ColTy::Str),
        ("sha256", ColTy::Str),
        ("edition_key", ColTy::Str),
        ("bibliography_json", ColTy::Json),
        ("verified_bibliography", ColTy::Bool),
        ("rights_tier", ColTy::Str),
        ("text_layer_json", ColTy::Json),
        ("page_offset_map_json", ColTy::Json),
        ("text_quality", ColTy::Str),
        ("entry_profile", ColTy::Str),
        ("created_at", ColTy::Str),
        ("schema_version", ColTy::Str),
    ],
    required: &["doc_id", "rights_tier"],
};

pub const SPEC_CLAUSES: RelationSpec = RelationSpec {
    relation: "corpus_clauses",
    key: "clause_id",
    columns: &[
        ("clause_id", ColTy::Str),
        ("source_id", ColTy::Str),
        ("text_layer_id", ColTy::Str),
        ("span_start", ColTy::Int),
        ("span_end", ColTy::Int),
        ("offset_semantics", ColTy::Str),
        ("sentence_index", ColTy::Int),
        ("line_start", ColTy::Int),
        ("line_end", ColTy::Int),
        ("page_pdf", ColTy::Int),
        ("page_printed", ColTy::Int),
        ("citation_address_json", ColTy::Json),
        ("quote", ColTy::Str),
        ("quote_sha256", ColTy::Str),
        ("quote_word_count", ColTy::Int),
        ("normalized_quote", ColTy::Str),
        ("rights_tier", ColTy::Str),
        ("redact_on_render", ColTy::Bool),
        ("bbox_json", ColTy::Json),
        ("extraction_probe_json", ColTy::Json),
        ("chunk_id", ColTy::Str),
        ("created_at", ColTy::Str),
        ("schema_version", ColTy::Str),
    ],
    required: &["source_id", "offset_semantics", "rights_tier"],
};

pub const SPEC_CLAIMS: RelationSpec = RelationSpec {
    relation: "corpus_claims",
    key: "claim_id",
    columns: &[
        ("claim_id", ColTy::Str),
        ("entry_id", ColTy::Str),
        ("unit_id", ColTy::Str),
        ("claim_text", ColTy::Str),
        ("claim_kind", ColTy::Str),
        ("scope", ColTy::Str),
        ("stance", ColTy::Str),
        ("support_tier", ColTy::Str),
        ("evidence_type", ColTy::Str),
        ("strength_rationale", ColTy::Str),
        ("provenance", ColTy::Str),
        ("locus_json", ColTy::Json),
        ("clause_refs_json", ColTy::Json),
        ("verbatim_ref_json", ColTy::Json),
        ("premises_json", ColTy::Json),
        ("supports_json", ColTy::Json),
        ("supported_by_json", ColTy::Json),
        ("contests_json", ColTy::Json),
        ("contested_by_json", ColTy::Json),
        ("tension_ids_json", ColTy::Json),
        ("cites_primary_json", ColTy::Json),
        ("cites_secondary_json", ColTy::Json),
        ("implicit_citations_json", ColTy::Json),
        ("interlocutors_json", ColTy::Json),
        ("coined_terms_json", ColTy::Json),
        ("flag_present", ColTy::Bool),
        ("flag_text", ColTy::Str),
        ("disposition", ColTy::Str),
        ("analytic_anchor_json", ColTy::Json),
        ("volatility_json", ColTy::Json),
        ("remediation_json", ColTy::Json),
        ("use_scope", ColTy::Str),
        ("derivation", ColTy::Str),
        ("confidence", ColTy::Str),
        ("needs_human_review", ColTy::Bool),
        ("build_provenance_json", ColTy::Json),
        ("created_at", ColTy::Str),
        ("schema_version", ColTy::Str),
    ],
    required: &["entry_id", "claim_text", "provenance", "derivation"],
};

pub const SPEC_EDGES: RelationSpec = RelationSpec {
    relation: "corpus_edges",
    key: "edge_id",
    columns: &[
        ("edge_id", ColTy::Str),
        ("entry_id", ColTy::Str),
        ("subject_id", ColTy::Str),
        ("relation", ColTy::Str),
        ("object_id", ColTy::Str),
        ("locator_json", ColTy::Json),
        ("provenance", ColTy::Str),
        ("support_tier", ColTy::Str),
        ("deriving_unit", ColTy::Str),
        ("note", ColTy::Str),
        ("created_at", ColTy::Str),
        ("schema_version", ColTy::Str),
    ],
    required: &["entry_id", "subject_id", "relation", "object_id"],
};

pub const SPEC_TENSIONS: RelationSpec = RelationSpec {
    relation: "corpus_tensions",
    key: "tension_id",
    columns: &[
        ("tension_id", ColTy::Str),
        ("entry_id", ColTy::Str),
        ("node_a_id", ColTy::Str),
        ("node_a_label", ColTy::Str),
        ("node_b_id", ColTy::Str),
        ("node_b_label", ColTy::Str),
        ("relation", ColTy::Str),
        ("directed", ColTy::Bool),
        ("evidence_locus_a", ColTy::Str),
        ("evidence_locus_b", ColTy::Str),
        ("description", ColTy::Str),
        ("unit_ids_json", ColTy::Json),
        ("claim_ids_json", ColTy::Json),
        ("created_at", ColTy::Str),
        ("schema_version", ColTy::Str),
    ],
    // node_b_label is NOT required: two source dialects (In-Game's labeled tensions,
    // Grammar's single-pentad-term rows) are legitimately one-labeled.
    required: &["entry_id", "node_a_label"],
};

pub const SPEC_TERMS: RelationSpec = RelationSpec {
    relation: "corpus_terms",
    key: "term_id",
    columns: &[
        ("term_id", ColTy::Str),
        ("canonical", ColTy::Str),
        ("variants_json", ColTy::Json),
        ("language", ColTy::Str),
        ("transliteration", ColTy::Str),
        ("first_locus", ColTy::Str),
        ("definition_claim_id", ColTy::Str),
        ("created_at", ColTy::Str),
        ("schema_version", ColTy::Str),
    ],
    required: &["canonical"],
};

pub const SPEC_GROUPS: RelationSpec = RelationSpec {
    relation: "corpus_groups",
    key: "group_id",
    columns: &[
        ("group_id", ColTy::Str),
        ("kind", ColTy::Str),
        ("entry_ids_json", ColTy::Json),
        ("payload_json", ColTy::Json),
        ("created_at", ColTy::Str),
        ("schema_version", ColTy::Str),
    ],
    required: &["kind"],
};

pub fn spec_for_kind(kind: &str) -> Option<&'static RelationSpec> {
    match kind {
        "sources" => Some(&SPEC_SOURCES),
        "clauses" => Some(&SPEC_CLAUSES),
        "claims" => Some(&SPEC_CLAIMS),
        "edges" => Some(&SPEC_EDGES),
        "tensions" => Some(&SPEC_TENSIONS),
        "terms" => Some(&SPEC_TERMS),
        "groups" => Some(&SPEC_GROUPS),
        _ => None,
    }
}

pub const ALL_KINDS: &[&str] = &[
    "sources", "clauses", "claims", "edges", "tensions", "terms", "groups",
];
