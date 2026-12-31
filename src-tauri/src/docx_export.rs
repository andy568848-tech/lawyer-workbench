use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn xml_esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn run_xml(text: &str, bold: bool, size_half_pt: u32, font: &str, color: Option<&str>) -> String {
    let mut rpr = format!(
        "<w:rFonts w:ascii=\"Times New Roman\" w:eastAsia=\"{font}\" w:hAnsi=\"Times New Roman\"/>"
    );
    if bold {
        rpr.push_str("<w:b/>");
    }
    rpr.push_str(&format!(
        "<w:sz w:val=\"{size_half_pt}\"/><w:szCs w:val=\"{size_half_pt}\"/>"
    ));
    if let Some(c) = color {
        rpr.push_str(&format!("<w:color w:val=\"{c}\"/>"));
    }
    format!(
        "<w:r><w:rPr>{rpr}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
        xml_esc(text)
    )
}

fn para_xml(
    text: &str,
    align: &str,
    bold: bool,
    size_half_pt: u32,
    font: &str,
    indent: bool,
    space_after: u32,
    color: Option<&str>,
) -> String {
    let mut ppr = format!(
        "<w:jc w:val=\"{align}\"/><w:spacing w:line=\"420\" w:lineRule=\"auto\" w:after=\"{space_after}\"/>"
    );
    if indent {
        ppr.push_str("<w:ind w:firstLineChars=\"200\" w:firstLine=\"560\"/>");
    }
    format!(
        "<w:p><w:pPr>{ppr}</w:pPr>{}</w:p>",
        run_xml(text, bold, size_half_pt, font, color)
    )
}

/// Pure-Rust zero-dependency OOXML (.docx) generator with Chinese judicial typography (黑体居中标题 + 仿宋首行缩进正文 + 规范表格).
pub fn build_formal_docx_bytes(
    title: &str,
    body_md: &str,
    header_text: &str,
    table_headers: Option<&[String]>,
    table_rows: Option<&[Vec<String>]>,
) -> Result<Vec<u8>, String> {
    let mut body = String::new();
    if !header_text.trim().is_empty() {
        body.push_str(&para_xml(
            header_text.trim(),
            "right",
            false,
            20,
            "楷体",
            false,
            160,
            Some("666666"),
        ));
    }
    body.push_str(&para_xml(title, "center", true, 36, "黑体", false, 240, None));

    for raw_line in body_md.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line == "---" {
            continue;
        }
        let clean = line.replace("**", "");
        if let Some(rest) = clean.strip_prefix("### ") {
            body.push_str(&para_xml(rest.trim(), "left", true, 28, "黑体", false, 120, None));
        } else if let Some(rest) = clean.strip_prefix("## ") {
            body.push_str(&para_xml(rest.trim(), "left", true, 30, "黑体", false, 160, None));
        } else if let Some(rest) = clean.strip_prefix("# ") {
            body.push_str(&para_xml(rest.trim(), "center", true, 34, "黑体", false, 200, None));
        } else if let Some(rest) = clean.strip_prefix("- ") {
            body.push_str(&para_xml(
                &format!("• {}", rest.trim()),
                "both",
                false,
                28,
                "仿宋",
                true,
                80,
                None,
            ));
        } else {
            body.push_str(&para_xml(&clean, "both", false, 28, "仿宋", true, 100, None));
        }
    }

    if let (Some(headers), Some(rows)) = (table_headers, table_rows) {
        if !headers.is_empty() {
            let mut tbl = String::from(
                "<w:tbl><w:tblPr><w:tblW w:w=\"9000\" w:type=\"dxa\"/>\
                 <w:tblBorders>\
                   <w:top w:val=\"single\" w:sz=\"6\" w:color=\"333333\"/>\
                   <w:bottom w:val=\"single\" w:sz=\"6\" w:color=\"333333\"/>\
                   <w:left w:val=\"single\" w:sz=\"4\" w:color=\"666666\"/>\
                   <w:right w:val=\"single\" w:sz=\"4\" w:color=\"666666\"/>\
                   <w:insideH w:val=\"single\" w:sz=\"4\" w:color=\"AAAAAA\"/>\
                   <w:insideV w:val=\"single\" w:sz=\"4\" w:color=\"AAAAAA\"/>\
                 </w:tblBorders></w:tblPr>",
            );
            tbl.push_str("<w:tr>");
            for h in headers {
                tbl.push_str(&format!(
                    "<w:tc><w:tcPr><w:shd w:val=\"clear\" w:fill=\"F3EFE6\"/></w:tcPr>{}</w:tc>",
                    para_xml(h, "center", true, 22, "黑体", false, 40, None)
                ));
            }
            tbl.push_str("</w:tr>");
            for row in rows {
                tbl.push_str("<w:tr>");
                for cell in row {
                    tbl.push_str(&format!(
                        "<w:tc>{}</w:tc>",
                        para_xml(cell, "left", false, 21, "仿宋", false, 40, None)
                    ));
                }
                tbl.push_str("</w:tr>");
            }
            tbl.push_str("</w:tbl>");
            body.push_str(&tbl);
        }
    }

    let document_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
         <w:body>{body}\
           <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
           <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\"/></w:sectPr>\
         </w:body></w:document>"
    );

    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
        <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
        <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
        <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
        </Types>";

    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
        </Relationships>";

    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("[Content_Types].xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(content_types.as_bytes()).map_err(|e| e.to_string())?;
        zip.start_file("_rels/.rels", opts).map_err(|e| e.to_string())?;
        zip.write_all(rels.as_bytes()).map_err(|e| e.to_string())?;
        zip.start_file("word/document.xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(document_xml.as_bytes()).map_err(|e| e.to_string())?;
        zip.finish().map_err(|e| e.to_string())?;
    }
    Ok(buf.into_inner())
}
