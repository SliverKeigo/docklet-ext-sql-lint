use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    #[serde(default)]
    dialect: String,
    #[serde(default)]
    sql: Option<String>,
    #[serde(default)]
    options: Value,
    #[serde(default)]
    data: DataInput,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DataInput {
    #[serde(default)]
    query_context: Option<QueryContext>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueryContext {
    #[serde(default)]
    sql: String,
    #[serde(default)]
    dialect: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportItem {
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    badge: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    meta: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportSection {
    title: String,
    items: Vec<ReportItem>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ExtView {
    Report {
        label: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        sections: Vec<ReportSection>,
    },
    Markdown {
        label: String,
        text: String,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExtExport {
    label: String,
    file_name: String,
    ext: String,
    content: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    subtitle: Option<String>,
    views: Vec<ExtView>,
    exports: Vec<ExtExport>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TokKind {
    Word,
    QuotedIdent,
    StringLit,
    Number,
    Symbol,
    Semicolon,
}

#[derive(Debug, Clone)]
struct Token {
    kind: TokKind,
    text: String,
    upper: String,
    line: usize,
    start: usize,
    end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Severity {
    Danger,
    Warning,
    Info,
}

impl Severity {
    fn tone(self) -> &'static str {
        match self {
            Severity::Danger => "danger",
            Severity::Warning => "warning",
            Severity::Info => "signal",
        }
    }

    fn badge(self) -> &'static str {
        match self {
            Severity::Danger => "高危",
            Severity::Warning => "警告",
            Severity::Info => "建议",
        }
    }
}

#[derive(Debug, Clone)]
struct Finding {
    rule: &'static str,
    severity: Severity,
    line: usize,
    stmt_index: usize,
    title: String,
    detail: String,
    snippet: String,
}

fn tokenize(sql: &str, dialect: &str) -> Vec<Token> {
    let mysql_backslash = dialect == "mysql";
    let allow_brackets = dialect == "mssql" || dialect == "sqlite";
    let bytes = sql.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    let mut line = 1usize;
    let mut out = Vec::new();

    while i < n {
        let b = bytes[i];
        if b == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Line comment --
        if b == b'-' && i + 1 < n && bytes[i + 1] == b'-' {
            i += 2;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // MySQL # line comment
        if dialect == "mysql" && b == b'#' {
            i += 1;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment /* ... */
        if b == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < n && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            i = (i + 2).min(n);
            continue;
        }
        // PostgreSQL $tag$...$tag$ dollar-quoted string
        if dialect == "postgres" && b == b'$' {
            let mut j = i + 1;
            let valid_tag = if j < n && bytes[j] == b'$' {
                true
            } else if j < n && (bytes[j].is_ascii_alphabetic() || bytes[j] == b'_') {
                j += 1;
                while j < n && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                    j += 1;
                }
                j < n && bytes[j] == b'$'
            } else {
                false
            };
            if valid_tag {
                let start = i;
                let start_line = line;
                let delim = &bytes[i..=j];
                let delim_len = delim.len();
                i = j + 1;
                let body_start = i;
                let mut body_end = n;
                while i < n {
                    if i + delim_len <= n && &bytes[i..i + delim_len] == delim {
                        body_end = i;
                        i += delim_len;
                        break;
                    }
                    if bytes[i] == b'\n' {
                        line += 1;
                    }
                    i += 1;
                }
                let inner = sql[body_start..body_end].to_string();
                out.push(Token { kind: TokKind::StringLit, text: inner, upper: String::new(), line: start_line, start, end: i });
                continue;
            }
        }
        // Oracle q'[...]' quote
        if (b == b'q' || b == b'Q') && i + 2 < n && bytes[i + 1] == b'\'' && bytes[i + 2].is_ascii() {
            let start = i;
            let start_line = line;
            let open = bytes[i + 2];
            let close = match open {
                b'[' => b']',
                b'(' => b')',
                b'{' => b'}',
                b'<' => b'>',
                other => other,
            };
            i += 3;
            while i < n {
                if bytes[i] == b'\n' {
                    line += 1;
                }
                if bytes[i] == close && i + 1 < n && bytes[i + 1] == b'\'' {
                    i += 2;
                    break;
                }
                i += 1;
            }
            let raw = &sql[start..i];
            out.push(Token { kind: TokKind::StringLit, text: raw.to_string(), upper: String::new(), line: start_line, start, end: i });
            continue;
        }
        // National or escape string literal N'...' / E'...' / '...'
        if b == b'\'' || ((b == b'n' || b == b'N' || b == b'e' || b == b'E') && i + 1 < n && bytes[i + 1] == b'\'') {
            let start = i;
            let start_line = line;
            let esc_bs = mysql_backslash || b == b'e' || b == b'E';
            if b != b'\'' {
                i += 1;
            }
            i += 1; // opening '
            let mut inner = String::new();
            while i < n {
                let ch = bytes[i];
                if ch == b'\n' {
                    line += 1;
                }
                if esc_bs && ch == b'\\' && i + 1 < n {
                    let esc = sql[i + 1..].chars().next().unwrap();
                    if esc == '\n' {
                        line += 1;
                    }
                    i += 1 + esc.len_utf8();
                    continue;
                }
                if ch == b'\'' {
                    if i + 1 < n && bytes[i + 1] == b'\'' {
                        inner.push('\'');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                // Advance full UTF-8 char
                let ch_str = sql[i..].chars().next().unwrap();
                inner.push(ch_str);
                i += ch_str.len_utf8();
            }
            out.push(Token { kind: TokKind::StringLit, text: inner, upper: String::new(), line: start_line, start, end: i });
            continue;
        }
        // Quoted identifiers: "...", `...`, and [...] for MSSQL / SQLite
        if b == b'"' || b == b'`' || (allow_brackets && b == b'[') {
            let start = i;
            let start_line = line;
            let close = if b == b'[' { b']' } else { b };
            i += 1;
            let mut ident = String::new();
            while i < n {
                let ch = bytes[i];
                if ch == b'\n' {
                    line += 1;
                }
                if ch == close {
                    if i + 1 < n && bytes[i + 1] == close {
                        ident.push(close as char);
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                let ch_str = sql[i..].chars().next().unwrap();
                ident.push(ch_str);
                i += ch_str.len_utf8();
            }
            let upper = ident.to_uppercase();
            out.push(Token { kind: TokKind::QuotedIdent, text: ident, upper, line: start_line, start, end: i });
            continue;
        }
        // Numbers
        if b.is_ascii_digit() {
            let start = i;
            while i < n && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let s = &sql[start..i];
            out.push(Token { kind: TokKind::Number, text: s.to_string(), upper: s.to_string(), line, start, end: i });
            continue;
        }
        // Words (ASCII + UTF-8 identifiers)
        if b.is_ascii_alphabetic() || b == b'_' || b >= 0x80 {
            let start = i;
            while i < n {
                let c = bytes[i];
                if c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || (c == b'#' && dialect != "mysql") {
                    i += 1;
                } else if c >= 0x80 {
                    let ch = sql[i..].chars().next().unwrap();
                    i += ch.len_utf8();
                } else {
                    break;
                }
            }
            let s = &sql[start..i];
            out.push(Token { kind: TokKind::Word, text: s.to_string(), upper: s.to_uppercase(), line, start, end: i });
            continue;
        }
        // Semicolon
        if b == b';' {
            out.push(Token { kind: TokKind::Semicolon, text: ";".into(), upper: ";".into(), line, start: i, end: i + 1 });
            i += 1;
            continue;
        }
        // Two-char comparison operators (byte-slice match avoids mid-UTF-8 panic)
        let start = i;
        if let Some(pair_bytes @ (b"<>" | b"!=" | b"<=" | b">=" | b"||" | b"::")) = bytes.get(i..i + 2) {
            let pair = std::str::from_utf8(pair_bytes).unwrap();
            out.push(Token { kind: TokKind::Symbol, text: pair.into(), upper: pair.into(), line, start, end: i + 2 });
            i += 2;
            continue;
        }
        let ch = sql[i..].chars().next().unwrap();
        let end = i + ch.len_utf8();
        let s = &sql[i..end];
        out.push(Token { kind: TokKind::Symbol, text: s.into(), upper: s.into(), line, start, end });
        i = end;
    }

    out
}

fn split_statements(tokens: &[Token]) -> Vec<&[Token]> {
    let mut stmts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    for (idx, t) in tokens.iter().enumerate() {
        match t.kind {
            TokKind::Symbol if t.text == "(" => depth += 1,
            TokKind::Symbol if t.text == ")" => depth = (depth - 1).max(0),
            TokKind::Semicolon if depth == 0 => {
                if idx > start {
                    stmts.push(&tokens[start..idx]);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    if start < tokens.len() {
        stmts.push(&tokens[start..]);
    }
    stmts
}

fn compact_snippet(sql: &str, stmt: &[Token]) -> String {
    let (Some(first), Some(last)) = (stmt.first(), stmt.last()) else {
        return String::new();
    };
    let raw = sql.get(first.start..last.end).unwrap_or("");
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > 110 {
        let head: String = collapsed.chars().take(107).collect();
        format!("{head}…")
    } else {
        collapsed
    }
}

fn is_word(t: &Token, kw: &str) -> bool {
    t.kind == TokKind::Word && t.upper == kw
}

fn is_sym(t: &Token, sym: &str) -> bool {
    t.kind == TokKind::Symbol && t.text == sym
}

fn is_ident(t: &Token) -> bool {
    matches!(t.kind, TokKind::Word | TokKind::QuotedIdent)
}

fn matching_paren(stmt: &[Token], open_idx: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, t) in stmt.iter().enumerate().skip(open_idx) {
        if is_sym(t, "(") {
            depth += 1;
        } else if is_sym(t, ")") {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Returns the first top-level verb of a statement (skipping `WITH ... AS (...)` CTE prefix).
fn primary_verb(stmt: &[Token]) -> Option<(usize, &str)> {
    let first = stmt.first()?;
    if !is_word(first, "WITH") {
        return if first.kind == TokKind::Word { Some((0, first.upper.as_str())) } else { None };
    }
    let mut depth = 0i32;
    for (i, t) in stmt.iter().enumerate().skip(1) {
        if is_sym(t, "(") {
            depth += 1;
        } else if is_sym(t, ")") {
            depth = (depth - 1).max(0);
        } else if depth == 0 && matches!(t.upper.as_str(), "SELECT" | "INSERT" | "UPDATE" | "DELETE" | "MERGE") && t.kind == TokKind::Word {
            return Some((i, t.upper.as_str()));
        }
    }
    None
}

const INDEX_BREAKING_FUNCS: &[&str] = &[
    "LOWER", "UPPER", "TRIM", "LTRIM", "RTRIM", "SUBSTR", "SUBSTRING", "LEFT", "RIGHT",
    "TO_CHAR", "TO_DATE", "TO_NUMBER", "TO_TIMESTAMP", "CAST", "CONVERT", "DATE", "YEAR",
    "MONTH", "DAY", "DATE_TRUNC", "EXTRACT", "COALESCE", "NVL", "ISNULL", "IFNULL", "ABS",
    "ROUND", "FLOOR", "CEIL", "LENGTH", "LEN", "CHAR_LENGTH", "REPLACE", "CONCAT",
];

const CAST_TYPE_AND_CLAUSE_KWS: &[&str] = &[
    "AS", "FROM", "WITH", "WITHOUT", "ZONE", "PRECISION", "VARYING", "CHARACTER",
    "DATE", "TIMESTAMP", "TIMESTAMPTZ", "INT", "INTEGER", "TINYINT", "SMALLINT", "MEDIUMINT",
    "BIGINT", "SIGNED", "UNSIGNED", "VARCHAR", "VARCHAR2", "NVARCHAR", "NVARCHAR2",
    "NUMERIC", "DECIMAL", "NUMBER", "CHAR", "NCHAR", "TEXT", "CLOB", "TIME", "DATETIME",
    "DATETIME2", "FLOAT", "DOUBLE", "REAL", "BOOLEAN", "BOOL", "BIT", "JSON", "JSONB", "UUID",
    "YEAR", "MONTH", "DAY", "HOUR", "MINUTE", "SECOND", "QUARTER", "WEEK", "EPOCH",
    "NULL", "TRUE", "FALSE",
];

const MONEY_COL_HINTS: &[&str] = &[
    "PRICE", "AMOUNT", "AMT", "MONEY", "SALARY", "FEE", "BALANCE", "COST", "TAX", "TOTAL", "PAYMENT", "REVENUE",
];

fn looks_like_money_col(name: &str) -> bool {
    let up = name.to_uppercase();
    MONEY_COL_HINTS.iter().any(|h| up == *h || up.ends_with(&format!("_{h}")) || up.starts_with(&format!("{h}_")))
}

fn lint_statement(sql: &str, stmt: &[Token], stmt_idx: usize, dialect: &str, strict: bool, out: &mut Vec<Finding>) {
    let Some((verb_idx, verb)) = primary_verb(stmt) else {
        return;
    };
    let snippet = compact_snippet(sql, stmt);
    let stmt_line = stmt[verb_idx].line;

    // 1. Destructive DDL: DROP TABLE / DATABASE / SCHEMA or TRUNCATE
    if verb == "DROP" {
        if let Some(obj) = stmt.get(verb_idx + 1) {
            if matches!(obj.upper.as_str(), "TABLE" | "DATABASE" | "SCHEMA" | "VIEW") {
                out.push(Finding {
                    rule: "DESTRUCTIVE_DDL",
                    severity: Severity::Danger,
                    line: stmt_line,
                    stmt_index: stmt_idx,
                    title: format!("破坏性 DDL：DROP {}", obj.upper),
                    detail: "DROP 操作会直接删除对象及关联数据，请确认目标环境非生产库并已做好结构/数据备份。".into(),
                    snippet: snippet.clone(),
                });
            }
        }
    } else if verb == "TRUNCATE" {
        out.push(Finding {
            rule: "DESTRUCTIVE_DDL",
            severity: Severity::Danger,
            line: stmt_line,
            stmt_index: stmt_idx,
            title: "高危清空操作：TRUNCATE".into(),
            detail: "TRUNCATE 在多数数据库中不可回滚且不触发行级触发器，执行前请确认目标表与环境。".into(),
            snippet: snippet.clone(),
        });
    }

    // 2. UPDATE / DELETE without WHERE, or tautology WHERE 1 = 1 / WHERE TRUE
    if verb == "UPDATE" || verb == "DELETE" {
        let mut depth = 0i32;
        let mut where_pos = None;
        for (i, t) in stmt.iter().enumerate().skip(verb_idx + 1) {
            if is_sym(t, "(") {
                depth += 1;
            } else if is_sym(t, ")") {
                depth = (depth - 1).max(0);
            } else if depth == 0 && is_word(t, "WHERE") {
                where_pos = Some(i);
                break;
            }
        }
        match where_pos {
            None => {
                out.push(Finding {
                    rule: "NO_WHERE_MUTATION",
                    severity: Severity::Danger,
                    line: stmt_line,
                    stmt_index: stmt_idx,
                    title: format!("{verb} 缺少 WHERE 条件（将影响全表）"),
                    detail: format!("该 {verb} 语句未包含任何 WHERE 过滤条件，执行将直接改写或清空整张表！请补充明确的主键或业务筛选条件。"),
                    snippet: snippet.clone(),
                });
            }
            Some(wp) => {
                let tail = &stmt[wp + 1..];
                let tautology_one_eq_one = tail.len() == 3
                    && tail[0].kind == TokKind::Number
                    && is_sym(&tail[1], "=")
                    && tail[2].kind == TokKind::Number
                    && tail[0].text == tail[2].text;
                let tautology_true = tail.len() == 1 && is_word(&tail[0], "TRUE");
                if tautology_one_eq_one || tautology_true {
                    out.push(Finding {
                        rule: "TAUTOLOGY_WHERE",
                        severity: Severity::Danger,
                        line: stmt[wp].line,
                        stmt_index: stmt_idx,
                        title: format!("{verb} 使用恒真条件 WHERE（等同全表生效）"),
                        detail: "WHERE 子句仅包含恒真表达式（如 1 = 1 或 TRUE），实际效果等同于无 WHERE 全表修改/删除。".into(),
                        snippet: snippet.clone(),
                    });
                }
            }
        }
    }

    // 3. CREATE TABLE checks: missing PRIMARY KEY + FLOAT/DOUBLE/REAL for money columns
    if verb == "CREATE" && stmt.len() >= 3 {
        let mut is_create_table = false;
        let mut table_kw_idx = 0usize;
        for (i, t) in stmt.iter().enumerate().take(6) {
            if is_word(t, "TABLE") {
                is_create_table = true;
                table_kw_idx = i;
                break;
            }
        }
        if is_create_table {
            // Skip CREATE TABLE ... AS SELECT
            let has_as_select = stmt
                .windows(2)
                .any(|w| is_word(&w[0], "AS") && is_word(&w[1], "SELECT"));
            if !has_as_select {
                if let Some(open_p) = stmt.iter().enumerate().skip(table_kw_idx + 1).find(|(_, t)| is_sym(t, "(")).map(|(i, _)| i) {
                    if let Some(close_p) = matching_paren(stmt, open_p) {
                        let body = &stmt[open_p + 1..close_p];
                        let has_pk = body.windows(2).any(|w| is_word(&w[0], "PRIMARY") && is_word(&w[1], "KEY"));
                        if !has_pk {
                            out.push(Finding {
                                rule: "CREATE_TABLE_NO_PK",
                                severity: Severity::Warning,
                                line: stmt_line,
                                stmt_index: stmt_idx,
                                title: "CREATE TABLE 未定义 PRIMARY KEY 主键".into(),
                                detail: "缺少主键会影响行级编辑、主从复制与索引聚簇性能，建议显式声明 PRIMARY KEY。".into(),
                                snippet: snippet.clone(),
                            });
                        }

                        // Split top-level column definitions by comma and inspect money + float pairs.
                        let mut col_start = 0usize;
                        let mut d = 0i32;
                        for idx in 0..=body.len() {
                            let is_sep = idx == body.len() || (d == 0 && is_sym(&body[idx], ","));
                            if idx < body.len() {
                                if is_sym(&body[idx], "(") {
                                    d += 1;
                                } else if is_sym(&body[idx], ")") {
                                    d = (d - 1).max(0);
                                }
                            }
                            if is_sep && idx > col_start {
                                let def = &body[col_start..idx];
                                if def.len() >= 2 && is_ident(&def[0]) && def[1].kind == TokKind::Word {
                                    let col_name = &def[0].text;
                                    let col_type = def[1].upper.as_str();
                                    let is_constraint = matches!(
                                        def[0].upper.as_str(),
                                        "PRIMARY" | "FOREIGN" | "UNIQUE" | "CHECK" | "CONSTRAINT" | "INDEX" | "KEY"
                                    );
                                    if !is_constraint
                                        && looks_like_money_col(col_name)
                                        && matches!(col_type, "FLOAT" | "DOUBLE" | "REAL" | "BINARY_FLOAT" | "BINARY_DOUBLE")
                                    {
                                        out.push(Finding {
                                            rule: "FLOAT_FOR_MONEY",
                                            severity: Severity::Warning,
                                            line: def[0].line,
                                            stmt_index: stmt_idx,
                                            title: format!("金额列「{col_name}」使用浮点类型 {col_type}"),
                                            detail: "二进制浮点类型会导致金额精度丢失（如 0.1 + 0.2 != 0.3），请改用 DECIMAL(p, s) / NUMERIC / Oracle NUMBER(p, 2)。".into(),
                                            snippet: snippet.clone(),
                                        });
                                    }
                                }
                                col_start = idx + 1;
                            }
                        }
                    }
                }
            }
        }
    }

    // 4. Scan statement tokens for universal SQL performance & correctness anti-patterns
    let mut reported_select_star = false;
    let mut reported_leading_like = false;
    let mut reported_not_in_sub = false;
    let mut reported_func_where = false;
    let mut reported_in_limit = false;
    let mut reported_cross_join = false;

    let mut select_stack: Vec<bool> = vec![false];
    for i in 0..stmt.len() {
        let t = &stmt[i];
        if is_sym(t, "(") {
            select_stack.push(false);
        } else if is_sym(t, ")") {
            if select_stack.len() > 1 {
                select_stack.pop();
            }
        } else if t.kind == TokKind::Word {
            if t.upper == "SELECT" {
                *select_stack.last_mut().unwrap() = true;
            } else if matches!(
                t.upper.as_str(),
                "FROM" | "INTO" | "WHERE" | "GROUP" | "HAVING" | "ORDER" | "LIMIT" | "FETCH" | "UNION" | "INTERSECT" | "EXCEPT" | "MINUS" | "SET" | "VALUES"
            ) {
                *select_stack.last_mut().unwrap() = false;
            }
        }

        // 4a. SELECT * or SELECT alias.* (including SELECT TOP N * / SELECT DISTINCT *, ignoring COUNT(*) and multiplication)
        if strict && !reported_select_star && is_sym(t, "*") && *select_stack.last().unwrap() {
            let prev = i.checked_sub(1).and_then(|p| stmt.get(p));
            let next = stmt.get(i + 1);
            let is_qualified_star = prev.is_some_and(|p| is_sym(p, "."));
            let is_unqualified_star = !prev.is_some_and(|p| is_sym(p, "("))
                && next.is_none_or(|n| {
                    is_sym(n, ",")
                        || is_sym(n, ")")
                        || (n.kind == TokKind::Word
                            && matches!(
                                n.upper.as_str(),
                                "FROM" | "INTO" | "WHERE" | "GROUP" | "HAVING" | "ORDER" | "LIMIT" | "FETCH" | "UNION" | "INTERSECT" | "EXCEPT" | "MINUS"
                            ))
                });
            if is_qualified_star || is_unqualified_star {
                reported_select_star = true;
                out.push(Finding {
                    rule: "SELECT_STAR",
                    severity: Severity::Info,
                    line: t.line,
                    stmt_index: stmt_idx,
                    title: "使用了 SELECT * 查询全部列".into(),
                    detail: "显式列出所需字段可减少回表 I/O、降低网络传输体积，并避免表新增大字段（CLOB/BLOB）后拖慢接口。".into(),
                    snippet: snippet.clone(),
                });
            }
        }

        // 4b. LIKE '%...' or LIKE '_...' leading wildcard
        if !reported_leading_like && (is_word(t, "LIKE") || is_word(t, "ILIKE")) {
            if let Some(pat) = stmt.get(i + 1) {
                if pat.kind == TokKind::StringLit && (pat.text.starts_with('%') || pat.text.starts_with('_')) {
                    reported_leading_like = true;
                    out.push(Finding {
                        rule: "LEADING_WILDCARD_LIKE",
                        severity: Severity::Warning,
                        line: t.line,
                        stmt_index: stmt_idx,
                        title: format!("前导通配符模糊查询：{} '{}'", t.upper, pat.text),
                        detail: "以 `%` 或 `_` 开头的 LIKE 无法利用普通 B-Tree 索引做范围扫描，大表会退化为全表扫描；可考虑前缀匹配、倒排/全文索引或 trigram 索引。".into(),
                        snippet: snippet.clone(),
                    });
                }
            }
        }

        // 4c. NOT IN (SELECT ...) NULL pitfall
        if !reported_not_in_sub
            && is_word(t, "NOT")
            && stmt.get(i + 1).is_some_and(|n| is_word(n, "IN"))
            && stmt.get(i + 2).is_some_and(|n| is_sym(n, "("))
            && stmt.get(i + 3).is_some_and(|n| is_word(n, "SELECT") || is_word(n, "WITH"))
        {
            reported_not_in_sub = true;
            out.push(Finding {
                rule: "NOT_IN_SUBQUERY",
                severity: Severity::Warning,
                line: t.line,
                stmt_index: stmt_idx,
                title: "NOT IN 子查询存在 NULL 空集陷阱".into(),
                detail: "只要子查询结果中出现任意一条 NULL，整个 NOT IN 将返回 0 行且通常性能较差；建议改写为 NOT EXISTS 或 LEFT JOIN ... IS NULL。".into(),
                snippet: snippet.clone(),
            });
        }

        // 4d. Huge IN (...) list (Oracle ORA-01795 hard cap at 1000 items!)
        if !reported_in_limit && is_word(t, "IN") && stmt.get(i + 1).is_some_and(|n| is_sym(n, "(")) {
            if let Some(close) = matching_paren(stmt, i + 1) {
                let inner = &stmt[i + 2..close];
                let is_subquery = inner.first().is_some_and(|f| is_word(f, "SELECT") || is_word(f, "WITH"));
                if !is_subquery && !inner.is_empty() {
                    let mut d = 0i32;
                    let mut commas = 0usize;
                    for tok in inner {
                        if is_sym(tok, "(") {
                            d += 1;
                        } else if is_sym(tok, ")") {
                            d = (d - 1).max(0);
                        } else if d == 0 && is_sym(tok, ",") {
                            commas += 1;
                        }
                    }
                    let count = commas + 1;
                    if dialect == "oracle" && count > 1000 {
                        reported_in_limit = true;
                        out.push(Finding {
                            rule: "ORACLE_IN_LIMIT",
                            severity: Severity::Danger,
                            line: t.line,
                            stmt_index: stmt_idx,
                            title: format!("Oracle IN 列表包含 {count} 项（超过 1000 上限）"),
                            detail: "Oracle 单条 IN (...) 最多允许 1000 个元素，超出会直接抛出 ORA-01795；请拆批、改用临时表 JOIN 或使用 (1, col) IN ((1, v1), ...)。".into(),
                            snippet: snippet.clone(),
                        });
                    } else if count > 500 {
                        reported_in_limit = true;
                        out.push(Finding {
                            rule: "LARGE_IN_LIST",
                            severity: Severity::Warning,
                            line: t.line,
                            stmt_index: stmt_idx,
                            title: format!("IN 列表包含 {count} 项，列表过长"),
                            detail: "超长 IN 列表会显著增加 SQL 硬解析开销与执行计划缓存占用，建议改用临时表、VALUES 表值构造或数组绑定参数。".into(),
                            snippet: snippet.clone(),
                        });
                    }
                }
            }
        }

        // 4e. Explicit CROSS JOIN
        if !reported_cross_join && is_word(t, "CROSS") && stmt.get(i + 1).is_some_and(|n| is_word(n, "JOIN")) {
            reported_cross_join = true;
            out.push(Finding {
                rule: "CROSS_JOIN",
                severity: Severity::Warning,
                line: t.line,
                stmt_index: stmt_idx,
                title: "使用了 CROSS JOIN 笛卡尔积连接".into(),
                detail: "CROSS JOIN 会将两表行数相乘（N × M），若非刻意生成组合维度，请改用带 ON 关联条件的 INNER/LEFT JOIN。".into(),
                snippet: snippet.clone(),
            });
        }
    }

    // 5. WHERE clause checks: function on indexed column + multiple OR predicates
    let mut where_depth = 0i32;
    let mut top_where: Option<usize> = None;
    for (i, t) in stmt.iter().enumerate().skip(verb_idx + 1) {
        if is_sym(t, "(") {
            where_depth += 1;
        } else if is_sym(t, ")") {
            where_depth = (where_depth - 1).max(0);
        } else if where_depth == 0 && is_word(t, "WHERE") {
            top_where = Some(i);
            break;
        }
    }
    if let Some(wp) = top_where {
        // Slice until top-level GROUP / ORDER / HAVING / LIMIT / FETCH / UNION
        let mut end = stmt.len();
        let mut d = 0i32;
        for (i, t) in stmt.iter().enumerate().skip(wp + 1) {
            if is_sym(t, "(") {
                d += 1;
            } else if is_sym(t, ")") {
                d = (d - 1).max(0);
            } else if d == 0 && matches!(t.upper.as_str(), "GROUP" | "ORDER" | "HAVING" | "LIMIT" | "FETCH" | "UNION" | "MINUS" | "INTERSECT") && t.kind == TokKind::Word {
                end = i;
                break;
            }
        }
        let where_toks = &stmt[wp + 1..end];
        let mut or_count = 0usize;
        let mut wd = 0i32;
        for (j, t) in where_toks.iter().enumerate() {
            if is_sym(t, "(") {
                wd += 1;
            } else if is_sym(t, ")") {
                wd = (wd - 1).max(0);
            } else if wd == 0 && is_word(t, "OR") {
                or_count += 1;
            }

            // Detect FUNC(col ...) = / > / < / LIKE / IN / NOT IN / NOT LIKE / BETWEEN (and RHS calls like 'a' = LOWER(col))
            if !reported_func_where
                && t.kind == TokKind::Word
                && INDEX_BREAKING_FUNCS.contains(&t.upper.as_str())
                && where_toks.get(j + 1).is_some_and(|n| is_sym(n, "("))
            {
                if let Some(close) = matching_paren(where_toks, j + 1) {
                    let is_cast_like = matches!(t.upper.as_str(), "CAST" | "CONVERT" | "EXTRACT");
                    let arg_has_ident = where_toks[j + 2..close].iter().any(|a| match a.kind {
                        TokKind::QuotedIdent => true,
                        TokKind::Word => {
                            if is_cast_like {
                                !CAST_TYPE_AND_CLAUSE_KWS.contains(&a.upper.as_str())
                            } else {
                                !matches!(a.upper.as_str(), "NULL" | "TRUE" | "FALSE")
                            }
                        }
                        _ => false,
                    });
                    let followed_by_cmp = where_toks.get(close + 1).is_some_and(|n| {
                        (n.kind == TokKind::Symbol && matches!(n.text.as_str(), "=" | "<>" | "!=" | "<" | ">" | "<=" | ">="))
                            || (n.kind == TokKind::Word && matches!(n.upper.as_str(), "IN" | "LIKE" | "ILIKE" | "BETWEEN"))
                            || (is_word(n, "NOT")
                                && where_toks
                                    .get(close + 2)
                                    .is_some_and(|n2| n2.kind == TokKind::Word && matches!(n2.upper.as_str(), "IN" | "LIKE" | "ILIKE" | "BETWEEN")))
                    });
                    let preceded_by_cmp = j.checked_sub(1).and_then(|p| where_toks.get(p)).is_some_and(|p| {
                        (p.kind == TokKind::Symbol && matches!(p.text.as_str(), "=" | "<>" | "!=" | "<" | ">" | "<=" | ">="))
                            || (p.kind == TokKind::Word && matches!(p.upper.as_str(), "LIKE" | "ILIKE"))
                    });
                    if arg_has_ident && (followed_by_cmp || preceded_by_cmp) {
                        reported_func_where = true;
                        out.push(Finding {
                            rule: "FUNCTION_ON_COLUMN",
                            severity: Severity::Warning,
                            line: t.line,
                            stmt_index: stmt_idx,
                            title: format!("WHERE 条件对列使用了函数 {}(…)", t.upper),
                            detail: "在过滤列上包裹函数或类型转换会导致普通 B-Tree 索引失效；建议改为对右侧常量计算（如范围条件 `dt >= ... AND dt < ...`），或建立对应的函数索引。".into(),
                            snippet: snippet.clone(),
                        });
                    }
                }
            }
        }
        if strict && or_count >= 2 {
            out.push(Finding {
                rule: "MULTIPLE_OR_WHERE",
                severity: Severity::Info,
                line: stmt[wp].line,
                stmt_index: stmt_idx,
                title: format!("WHERE 中包含 {or_count} 处 OR 条件"),
                detail: "多个 OR 条件跨不同索引列时容易引发全表扫描；同列条件建议改用 IN (...)，跨列大表查询可评估改写为 UNION ALL。".into(),
                snippet: snippet.clone(),
            });
        }
    }

    // 6. Strict: SELECT ... ORDER BY without LIMIT / FETCH / TOP / ROWNUM
    if strict && verb == "SELECT" {
        let mut d = 0i32;
        let mut order_line = None;
        let mut has_cap = false;
        for (i, t) in stmt.iter().enumerate().skip(verb_idx) {
            if is_sym(t, "(") {
                d += 1;
            } else if is_sym(t, ")") {
                d = (d - 1).max(0);
            } else if d == 0 && t.kind == TokKind::Word {
                if t.upper == "ORDER" && stmt.get(i + 1).is_some_and(|n| is_word(n, "BY")) {
                    order_line = Some(t.line);
                }
                if matches!(t.upper.as_str(), "LIMIT" | "FETCH" | "TOP" | "ROWNUM") {
                    has_cap = true;
                }
            }
        }
        if let Some(ol) = order_line {
            if !has_cap {
                out.push(Finding {
                    rule: "UNBOUNDED_ORDER_BY",
                    severity: Severity::Info,
                    line: ol,
                    stmt_index: stmt_idx,
                    title: "ORDER BY 排序查询未限制返回行数".into(),
                    detail: "对大表全量排序会消耗大量排序内存/临时表空间，建议补充 LIMIT / FETCH FIRST / TOP 分页上限。".into(),
                    snippet,
                });
            }
        }
    }
}

fn handle(req: Request) -> Response {
    let raw_opt = req
        .options
        .get("rawSql")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let ctx_sql = req
        .data
        .query_context
        .as_ref()
        .map(|c| c.sql.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let req_sql = req.sql.as_deref().map(str::trim).filter(|s| !s.is_empty());

    let Some(sql) = raw_opt.or(ctx_sql).or(req_sql) else {
        return Response {
            ok: false,
            error: Some("未检测到可审查的 SQL：请在 SQL 编辑器中输入语句，或在上方选项中粘贴 SQL 文本后重试。".into()),
            title: "SQL 安全与性能审查".into(),
            subtitle: None,
            views: vec![],
            exports: vec![],
        };
    };

    let dialect = req
        .data
        .query_context
        .as_ref()
        .and_then(|c| c.dialect.as_deref())
        .filter(|s| !s.is_empty())
        .unwrap_or(if req.dialect.is_empty() { "sql" } else { &req.dialect })
        .to_lowercase();
    let strict = req.options.get("strictMode").and_then(Value::as_bool).unwrap_or(true);

    let tokens = tokenize(sql, &dialect);
    let stmts = split_statements(&tokens);
    let mut findings = Vec::new();
    for (idx, stmt) in stmts.iter().enumerate() {
        lint_statement(sql, stmt, idx + 1, &dialect, strict, &mut findings);
    }

    findings.sort_by_key(|f| (f.severity, f.line, f.stmt_index));

    let danger_n = findings.iter().filter(|f| f.severity == Severity::Danger).count();
    let warn_n = findings.iter().filter(|f| f.severity == Severity::Warning).count();
    let info_n = findings.iter().filter(|f| f.severity == Severity::Info).count();

    let summary = if findings.is_empty() {
        format!("共审查 {} 条 {} 语句，未发现明显安全或性能风险。", stmts.len(), dialect.to_uppercase())
    } else {
        format!(
            "共审查 {} 条 {} 语句：发现 {danger_n} 项高危风险、{warn_n} 项性能/规范警告、{info_n} 项优化建议。",
            stmts.len(),
            dialect.to_uppercase()
        )
    };

    let to_item = |f: &Finding| ReportItem {
        title: format!("第 {} 行 · {} [{}]", f.line, f.title, f.rule),
        badge: Some(f.severity.badge().into()),
        tone: Some(f.severity.tone().into()),
        detail: Some(f.detail.clone()),
        meta: Some(format!("语句 #{} · {}", f.stmt_index, f.snippet)),
    };

    let mut sections = Vec::new();
    if findings.is_empty() {
        sections.push(ReportSection {
            title: "审查结论".into(),
            items: vec![ReportItem {
                title: "静态检查全部通过".into(),
                badge: Some("通过".into()),
                tone: Some("success".into()),
                detail: Some("未触发高危删改、索引失效或建表精度隐患规则。".into()),
                meta: Some(format!("模式：{}", if strict { "严格模式" } else { "标准模式" })),
            }],
        });
    } else {
        let dangers: Vec<ReportItem> = findings.iter().filter(|f| f.severity == Severity::Danger).map(to_item).collect();
        let warns: Vec<ReportItem> = findings.iter().filter(|f| f.severity == Severity::Warning).map(to_item).collect();
        let infos: Vec<ReportItem> = findings.iter().filter(|f| f.severity == Severity::Info).map(to_item).collect();
        if !dangers.is_empty() {
            sections.push(ReportSection { title: format!("高危安全风险 ({})", dangers.len()), items: dangers });
        }
        if !warns.is_empty() {
            sections.push(ReportSection { title: format!("性能与规范警告 ({})", warns.len()), items: warns });
        }
        if !infos.is_empty() {
            sections.push(ReportSection { title: format!("可读性与优化建议 ({})", infos.len()), items: infos });
        }
    }

    // Markdown audit report
    let mut md = format!("# SQL 安全与性能审查报告\n\n- **方言**：`{dialect}`\n- **审查模式**：{}\n- **语句数量**：{}\n- **结论**：{summary}\n\n", if strict { "严格模式" } else { "标准模式" }, stmts.len());
    if findings.is_empty() {
        md.push_str("本次静态审查未发现风险项。\n");
    } else {
        md.push_str("| 级别 | 行号 | 规则 | 问题说明 | 改进建议 |\n| --- | --- | --- | --- | --- |\n");
        for f in &findings {
            md.push_str(&format!(
                "| {} | L{} | `{}` | {} | {} |\n",
                f.severity.badge(),
                f.line,
                f.rule,
                f.title.replace('|', "\\|"),
                f.detail.replace('|', "\\|")
            ));
        }
    }

    Response {
        ok: true,
        error: None,
        title: "SQL 安全与性能审查".into(),
        subtitle: Some(if findings.is_empty() {
            format!("{} 条语句全部通过", stmts.len())
        } else {
            format!("高危 {danger_n} · 警告 {warn_n} · 建议 {info_n}")
        }),
        views: vec![
            ExtView::Report {
                label: "审查报告".into(),
                summary: Some(summary),
                sections,
            },
            ExtView::Markdown {
                label: "Markdown 报告".into(),
                text: md.clone(),
            },
        ],
        exports: vec![ExtExport {
            label: "导出审计报告 (.md)…".into(),
            file_name: "sql-lint-report.md".into(),
            ext: "md".into(),
            content: md,
        }],
    }
}

fn main() {
    let mut input = String::new();
    if io::stdin().read_to_string(&mut input).is_err() {
        return;
    }
    let resp = match serde_json::from_str::<Request>(&input) {
        Ok(req) => handle(req),
        Err(e) => Response {
            ok: false,
            error: Some(format!("扩展输入 JSON 解析失败：{e}")),
            title: "SQL 安全与性能审查".into(),
            subtitle: None,
            views: vec![],
            exports: vec![],
        },
    };
    let _ = serde_json::to_writer(io::stdout().lock(), &resp);
    let _ = io::stdout().write_all(b"\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lint_rules(sql: &str, dialect: &str, strict: bool) -> Vec<&'static str> {
        let tokens = tokenize(sql, dialect);
        let stmts = split_statements(&tokens);
        let mut findings = Vec::new();
        for (i, s) in stmts.iter().enumerate() {
            lint_statement(sql, s, i + 1, dialect, strict, &mut findings);
        }
        findings.into_iter().map(|f| f.rule).collect()
    }

    #[test]
    fn detects_dangerous_mutations_tautologies_and_destructive_ddl() {
        assert!(lint_rules("DELETE FROM users;", "postgres", true).contains(&"NO_WHERE_MUTATION"));
        assert!(lint_rules("UPDATE orders SET status = 'X';", "mysql", true).contains(&"NO_WHERE_MUTATION"));
        assert!(lint_rules("DELETE FROM users WHERE 1 = 1;", "oracle", true).contains(&"TAUTOLOGY_WHERE"));
        assert!(lint_rules("UPDATE users SET a = 1 WHERE TRUE;", "postgres", true).contains(&"TAUTOLOGY_WHERE"));
        assert!(lint_rules("TRUNCATE TABLE logs;", "mssql", true).contains(&"DESTRUCTIVE_DDL"));
        assert!(lint_rules("DROP TABLE archive;", "sqlite", true).contains(&"DESTRUCTIVE_DDL"));
        // Safe UPDATE with real predicate produces zero danger findings.
        assert!(lint_rules("UPDATE orders SET status = 'PAID' WHERE id = 42;", "postgres", true).is_empty());
    }

    #[test]
    fn detects_index_breakers_null_pitfalls_and_oracle_in_limit() {
        let sql = "SELECT * FROM users WHERE LOWER(email) = 'a@b.com' AND name LIKE '%li' AND id NOT IN (SELECT user_id FROM bans) ORDER BY created_at DESC;";
        let rules = lint_rules(sql, "oracle", true);
        assert!(rules.contains(&"SELECT_STAR"));
        assert!(rules.contains(&"FUNCTION_ON_COLUMN"));
        assert!(rules.contains(&"LEADING_WILDCARD_LIKE"));
        assert!(rules.contains(&"NOT_IN_SUBQUERY"));
        assert!(rules.contains(&"UNBOUNDED_ORDER_BY"));

        // COUNT(*) must NOT trigger SELECT_STAR.
        assert!(!lint_rules("SELECT COUNT(*) FROM users WHERE active = 1;", "postgres", true).contains(&"SELECT_STAR"));

        // Oracle > 1000 IN items triggers hard ORA-01795 danger rule.
        let list = (1..=1001).map(|n| n.to_string()).collect::<Vec<_>>().join(",");
        let big_in = format!("SELECT id FROM orders WHERE id IN ({list});");
        assert!(lint_rules(&big_in, "oracle", false).contains(&"ORACLE_IN_LIMIT"));
    }

    #[test]
    fn detects_ddl_missing_pk_and_float_money_columns_without_comment_false_positives() {
        let ddl = r#"
            -- DELETE FROM fake_in_comment;
            CREATE TABLE payments (
                order_id BIGINT NOT NULL,
                total_amount FLOAT NOT NULL,
                note VARCHAR(200) DEFAULT 'DELETE FROM fake_in_string'
            );
        "#;
        let rules = lint_rules(ddl, "mssql", true);
        assert!(rules.contains(&"CREATE_TABLE_NO_PK"));
        assert!(rules.contains(&"FLOAT_FOR_MONEY"));
        assert!(!rules.contains(&"NO_WHERE_MUTATION"), "comments and string literals must be ignored");
    }

    #[test]
    fn end_to_end_request_produces_report_and_markdown_export() {
        let req: Request = serde_json::from_value(json!({
            "dialect": "oracle",
            "options": { "strictMode": true, "rawSql": "" },
            "data": {
                "queryContext": {
                    "dialect": "oracle",
                    "sql": "DELETE FROM HR.EMPLOYEES;\nSELECT id FROM HR.DEPARTMENTS WHERE id = 1 FETCH FIRST 10 ROWS ONLY;"
                }
            }
        }))
        .unwrap();
        let resp = handle(req);
        assert!(resp.ok);
        assert_eq!(resp.views.len(), 2);
        assert_eq!(resp.exports.len(), 1);
        assert!(resp.exports[0].content.contains("NO_WHERE_MUTATION"));
    }

    #[test]
    fn handles_utf8_identifiers_and_backslash_escapes_without_panicking() {
        let rules = lint_rules("SELECT * FROM dbo.用户表 WHERE COUNT(数量) > 0;", "mssql", true);
        assert!(rules.contains(&"SELECT_STAR"));

        // MySQL backslash before multi-byte UTF-8 char must not panic.
        let mysql_rules = lint_rules(r"UPDATE files SET path = 'C:\文档\a.txt' WHERE id = 1;", "mysql", true);
        assert!(mysql_rules.is_empty(), "unexpected findings: {mysql_rules:?}");

        // Postgres E'...' escape with multi-byte char and Oracle q'...' with non-ASCII delimiter must not panic.
        let pg_rules = lint_rules(r"SELECT E'\中' FROM t;", "postgres", true);
        assert!(pg_rules.is_empty());
        let ora_rules = lint_rules("SELECT q'中' FROM dual;", "oracle", true);
        assert!(ora_rules.is_empty());
    }

    #[test]
    fn dialect_aware_mysql_hash_comments_and_postgres_arrays_and_dollar_quotes() {
        // MySQL # comment before WHERE must not swallow WHERE even with apostrophe inside comment.
        let safe_mysql = "DELETE FROM users # don't touch others\nWHERE id = 1;";
        assert!(lint_rules(safe_mysql, "mysql", true).is_empty());
        // MySQL # commenting out WHERE must trigger NO_WHERE_MUTATION.
        let unsafe_mysql = "DELETE FROM users # WHERE id = 1;";
        assert!(lint_rules(unsafe_mysql, "mysql", true).contains(&"NO_WHERE_MUTATION"));

        // Postgres ARRAY['a]b'] must not mis-lex [...] as bracket-quoted identifier.
        let pg_arr = "SELECT ARRAY['a]b'] FROM t; DELETE FROM users;";
        assert!(lint_rules(pg_arr, "postgres", true).contains(&"NO_WHERE_MUTATION"));

        // Postgres dollar-quoted string containing semicolon & DROP TABLE must not trigger DESTRUCTIVE_DDL.
        let pg_dollar = "SELECT $$; DROP TABLE x$$; SELECT $tag$; DROP TABLE y;$tag$;";
        let rules = lint_rules(pg_dollar, "postgres", true);
        assert!(!rules.contains(&"DESTRUCTIVE_DDL"), "got: {rules:?}");
    }

    #[test]
    fn select_star_and_function_on_column_accuracy() {
        // SELECT TOP N * and SELECT DISTINCT * must trigger SELECT_STAR.
        assert!(lint_rules("SELECT TOP 10 * FROM dbo.orders;", "mssql", true).contains(&"SELECT_STAR"));
        assert!(lint_rules("SELECT DISTINCT * FROM users;", "postgres", true).contains(&"SELECT_STAR"));
        // Arithmetic multiplication must NOT trigger SELECT_STAR.
        assert!(!lint_rules("SELECT price * qty FROM orders;", "postgres", true).contains(&"SELECT_STAR"));

        // CAST on constant literal must NOT false-positive on FUNCTION_ON_COLUMN.
        let cast_const = "SELECT id FROM orders WHERE CAST('2026-01-01' AS DATE) < created_at;";
        assert!(!lint_rules(cast_const, "postgres", true).contains(&"FUNCTION_ON_COLUMN"));
        // CAST on actual column MUST trigger FUNCTION_ON_COLUMN.
        let cast_col = "SELECT id FROM orders WHERE CAST(created_at AS DATE) = '2026-01-01';";
        assert!(lint_rules(cast_col, "postgres", true).contains(&"FUNCTION_ON_COLUMN"));

        // NOT IN, NOT LIKE, and RHS function calls MUST trigger FUNCTION_ON_COLUMN.
        assert!(lint_rules("SELECT id FROM users WHERE LOWER(email) NOT IN ('a', 'b');", "postgres", true).contains(&"FUNCTION_ON_COLUMN"));
        assert!(lint_rules("SELECT id FROM users WHERE LOWER(name) NOT LIKE 'test%';", "postgres", true).contains(&"FUNCTION_ON_COLUMN"));
        assert!(lint_rules("SELECT id FROM users WHERE 'a' = LOWER(email);", "postgres", true).contains(&"FUNCTION_ON_COLUMN"));
    }
}
