# docklet-ext-sql-lint

[Docklet](https://github.com/SliverKeigo/docklet-app) 的可选 **SQL 安全与性能审查（SQL Lint）** 扩展（纯 Rust 实现，零运行期依赖，单文件 < 500 KB）。预编译发布覆盖 macOS（`arm64` / `x64`）、Linux（`x64`）与 Windows（`x64`）。

## 功能特性

- **纯离线静态审查，永不执行 SQL**（查询结果面板标题栏 →「SQL 安全与性能审查」或 `⌘P`）：基于完整词法分析，准确跳过字符串字面量与单/多行注释，兼容 **Oracle / PostgreSQL / MySQL / SQL Server / SQLite** 五方言。
- **高危安全规则**：拦截无 `WHERE` 条件的 `UPDATE` / `DELETE`、恒真 `WHERE 1 = 1` / `WHERE TRUE` 删改、`DROP` / `TRUNCATE` 破坏性 DDL，以及 Oracle `IN (...)` 超过 1,000 项触发 `ORA-01795` 的线上报错风险。
- **性能与索引隐患诊断**：识别 `LIKE '%...'` 前导通配符、`NOT IN (SELECT ...)` 遇 `NULL` 返回空集陷阱、`WHERE` 左侧对列使用函数（如 `LOWER(col)` / `TO_CHAR(col)` / `YEAR(col)`）导致索引失效、显式 `CROSS JOIN` 或无条件多表逗号连接、以及严格模式下的 `SELECT *`、无上限 `ORDER BY` 与多 `OR` 条件。
- **建表 DDL 规范检查**：检测 `CREATE TABLE` 缺少 `PRIMARY KEY`、金额/价格/余额列误用 `FLOAT` / `DOUBLE` / `REAL` 浮点类型等精度隐患，并支持一键导出 Markdown 审计报告。

## 安装

在 Docklet 的 **设置 → 扩展** 中找到「SQL 安全与性能审查 (SQL Lint)」点击手动安装即可（永不静默自动下载），或本地构建后选择 **从本地目录安装…**。

## 本地开发与测试

```sh
cargo test
cargo build --release
mkdir -p dist/sql-lint
cp target/release/docklet-ext-sql-lint manifest.json dist/sql-lint/
```

## License

[MIT](./LICENSE)
