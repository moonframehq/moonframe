//! Bounded parsing of untrusted, UTF-8 XML documents.

/// Parse without external entities or DTDs. Callers bound the byte length before decoding.
pub fn parse(text: &str, nodes_limit: u32) -> Result<roxmltree::Document<'_>, roxmltree::Error> {
    roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions {
        nodes_limit,
        allow_dtd: false,
        ..roxmltree::ParsingOptions::default()
    })
}
