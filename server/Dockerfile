# ---------- Jekyll site stage: build the existing site to be served under /work ----------
FROM ruby:3.3-bookworm AS site
WORKDIR /srv/jekyll
COPY Gemfile Gemfile.lock ./
RUN bundle install
COPY . .
RUN bundle exec jekyll build --config _config.yml,server/jekyll-work.yml --destination /work-site

# ---------- Rust app stage ----------
FROM rust:1.100-bookworm AS builder
WORKDIR /app
COPY server/Cargo.toml server/Cargo.lock ./
COPY server/src ./src
COPY server/templates ./templates
COPY server/assets ./assets
RUN cargo build --release --locked

# ---------- runtime stage ----------
FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=builder /app/target/release/andreiepure-ro /usr/local/bin/andreiepure-ro
COPY --from=site /work-site /app/static/work
WORKDIR /app
ENV PORT=8080
ENV WORK_SITE_DIR=static/work
EXPOSE 8080
CMD ["andreiepure-ro"]
