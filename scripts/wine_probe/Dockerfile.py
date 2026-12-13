FROM wine32:probe
USER root
RUN dpkg --add-architecture i386 && apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends python3 file binutils && rm -rf /var/lib/apt/lists/*
ENTRYPOINT []
