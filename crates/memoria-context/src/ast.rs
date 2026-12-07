//! Tree-sitter 多语言 AST 符号与依赖提取（设计文档 5.4）。
//!
//! 支持 Rust / TypeScript / TSX / Python / Go / Java，未识别语言自动回退到正则符号提取。

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tree_sitter::{Language, Node, Parser};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AstSummary {
    pub language: String,
    pub symbols: Vec<String>,
    pub imports: Vec<String>,
}

fn language_for_ext(ext: &str) -> Option<(&'static str, Language)> {
    match ext.to_ascii_lowercase().as_str() {
        "rs" => Some(("rust", tree_sitter_rust::LANGUAGE.into())),
        "ts" | "js" | "mjs" | "cjs" => Some(("typescript", tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into())),
        "tsx" | "jsx" => Some(("tsx", tree_sitter_typescript::LANGUAGE_TSX.into())),
        "py" => Some(("python", tree_sitter_python::LANGUAGE.into())),
        "go" => Some(("go", tree_sitter_go::LANGUAGE.into())),
        "java" => Some(("java", tree_sitter_java::LANGUAGE.into())),
        _ => None,
    }
}

/// 根据文件路径后缀选择 Tree-sitter 语法解析源码，提取符号定义与 import 依赖。
pub fn parse_source_ast(path: &Path, source: &str) -> AstSummary {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let Some((lang_name, lang)) = language_for_ext(ext) else {
        return AstSummary {
            language: "unknown".into(),
            symbols: crate::extract_symbols(source),
            imports: Vec::new(),
        };
    };

    let mut parser = Parser::new();
    if parser.set_language(&lang).is_err() {
        return AstSummary {
            language: lang_name.into(),
            symbols: crate::extract_symbols(source),
            imports: Vec::new(),
        };
    }
    let Some(tree) = parser.parse(source, None) else {
        return AstSummary {
            language: lang_name.into(),
            symbols: Vec::new(),
            imports: Vec::new(),
        };
    };

    let mut symbols = BTreeSet::new();
    let mut imports = BTreeSet::new();
    let bytes = source.as_bytes();
    walk(tree.root_node(), bytes, &mut symbols, &mut imports);

    AstSummary {
        language: lang_name.into(),
        symbols: symbols.into_iter().take(64).collect(),
        imports: imports.into_iter().take(32).collect(),
    }
}

/// 直接解析磁盘上的文件（用于 IDE / Hook 上下文采集）。
pub fn parse_file_ast(path: &Path) -> Option<AstSummary> {
    let source = std::fs::read_to_string(path).ok()?;
    Some(parse_source_ast(path, &source))
}

fn walk(node: Node<'_>, src: &[u8], symbols: &mut BTreeSet<String>, imports: &mut BTreeSet<String>) {
    let kind = node.kind();
    match kind {
        // 函数 / 方法 / 类 / 结构体 / 接口 / Trait / Enum 定义
        "function_item"
        | "struct_item"
        | "enum_item"
        | "trait_item"
        | "function_declaration"
        | "method_definition"
        | "class_declaration"
        | "interface_declaration"
        | "type_alias_declaration"
        | "function_definition"
        | "class_definition"
        | "method_declaration"
        | "type_spec" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                if let Ok(text) = name_node.utf8_text(src) {
                    let clean = text.trim();
                    if clean.len() >= 2 {
                        symbols.insert(clean.to_string());
                    }
                }
            }
        }
        // Import / Use 依赖
        "use_declaration" | "import_statement" | "import_from_statement" | "import_declaration" | "import_spec" => {
            if let Ok(text) = node.utf8_text(src) {
                let first_line = text.lines().next().unwrap_or("").trim();
                if !first_line.is_empty() && first_line.len() <= 140 {
                    imports.insert(first_line.to_string());
                }
            }
        }
        _ => {}
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk(child, src, symbols, imports);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rust_ast() {
        let code = r#"
use std::collections::HashMap;
pub struct PoolManager {}
pub fn acquire_connection() {}
"#;
        let ast = parse_source_ast(Path::new("src/pool.rs"), code);
        assert_eq!(ast.language, "rust");
        assert!(ast.symbols.contains(&"PoolManager".to_string()));
        assert!(ast.symbols.contains(&"acquire_connection".to_string()));
        assert!(!ast.imports.is_empty());
    }

    #[test]
    fn parses_typescript_and_python_ast() {
        let ts = "import { db } from './db';\nexport class OrderService { createOrder() {} }";
        let ast_ts = parse_source_ast(Path::new("order.ts"), ts);
        assert!(ast_ts.symbols.contains(&"OrderService".to_string()));
        assert!(ast_ts.symbols.contains(&"createOrder".to_string()));

        let py = "import sqlite3\nclass CacheRepo:\n    def fetch_item(self):\n        pass\n";
        let ast_py = parse_source_ast(Path::new("cache.py"), py);
        assert!(ast_py.symbols.contains(&"CacheRepo".to_string()));
        assert!(ast_py.symbols.contains(&"fetch_item".to_string()));
    }

    #[test]
    fn parses_go_and_java_ast() {
        let go = "package main\nfunc HandleTimeout() {}\n";
        let ast_go = parse_source_ast(Path::new("main.go"), go);
        assert!(ast_go.symbols.contains(&"HandleTimeout".to_string()));

        let java = "public class HikariGuard { public void closeConn() {} }";
        let ast_java = parse_source_ast(Path::new("HikariGuard.java"), java);
        assert!(ast_java.symbols.contains(&"HikariGuard".to_string()));
        assert!(ast_java.symbols.contains(&"closeConn".to_string()));
    }
}
