# qasd

بحث سريع عن الملفات على القرص. مستودع عام برخصة MIT. ‏Rust.

## الأوامر
- بناء: `cargo build`، وللإصدار `cargo build --release`
- فحوص: `cargo test`، `cargo fmt`

## أين كل شيء
- `src/bin/qasdw.rs`: النافذة. `src/main.rs`: سطر الأوامر
- `src/query.rs`، `src/index.rs`، `src/engine.rs`: الاستعلام والفهرس والمحرك
- `src/mft.rs`، `src/usn.rs`، `src/live.rs`: قراءة القرص ومتابعة التغييرات
- `src/server.rs`، `src/pipe.rs`، `src/mcp.rs`: الخدمة والاتصال
- `src/git.rs`، `src/clean.rs`، `src/settings.rs`
- `CONTRIBUTING.md`: قواعد المساهمة

## لا تخالفه
- حدّث `CHANGELOG.md` مع كل تغيير.
- لا اعتمادية ثقيلة في مسار البحث.
- اتبع `rustfmt.toml`.
