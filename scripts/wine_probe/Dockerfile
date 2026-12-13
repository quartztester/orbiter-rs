FROM debian:bookworm
RUN dpkg --add-architecture i386 && apt-get update && \
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    wine wine32:i386 wine64 ca-certificates && rm -rf /var/lib/apt/lists/*
ENV WINEDEBUG=-all
ENTRYPOINT ["wine"]
