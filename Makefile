.PHONY: ci format lint test optimized docs audit

ci: format lint test optimized docs

format:
	cargo fmt --all -- --check

lint:
	cargo clippy --workspace --all-targets --all-features --locked -- -D warnings

test:
	cargo test --workspace --all-features --locked

optimized:
	cargo test --workspace --profile release-assertions --all-features --locked

docs:
	RUSTDOCFLAGS="-D warnings" cargo doc --workspace --document-private-items --no-deps --locked

audit:
	cargo deny --locked check advisories licenses sources bans
