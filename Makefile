-include .env

HOST ?= 127.0.0.1
PORT ?= 3456
export HOST PORT

FRONTEND_DIST := frontend/dist/index.html
FRONTEND_SRC := $(shell find frontend/src frontend/public -type f 2>/dev/null) \
	frontend/index.html frontend/package.json frontend/package-lock.json \
	frontend/tsconfig.json frontend/tsconfig.app.json frontend/tsconfig.node.json \
	frontend/vite.config.ts

.PHONY: build frontend backend run install dev-backend dev-frontend clean

build: frontend backend

frontend/node_modules: frontend/package.json frontend/package-lock.json
	cd frontend && npm ci
	@touch $@

$(FRONTEND_DIST): frontend/node_modules $(FRONTEND_SRC)
	cd frontend && npm run build
	@touch $@

frontend: $(FRONTEND_DIST)

backend: frontend
	cargo build --release

run: $(FRONTEND_DIST)
	cargo build
	./target/debug/lemon

install: build
	./scripts/install.sh --bin target/release/lemon

dev-backend:
	cargo run

dev-frontend: frontend/node_modules
	cd frontend && npm run dev -- --host $(HOST)

clean:
	cargo clean
	rm -rf frontend/dist
