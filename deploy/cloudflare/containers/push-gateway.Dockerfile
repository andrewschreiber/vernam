# syntax=docker/dockerfile:1
# The hosted push-gateway on Cloudflare Containers: the image built by
# services/push-gateway/Dockerfile (the one recipe, with VERNAM_GIT_COMMIT for GET /source),
# plus the persistence wrapper. deploy.sh builds the base for linux/amd64 and passes its tag.
ARG BASE=vernam-push-gateway-base:local
FROM ${BASE}
USER root
RUN apt-get update \
 && apt-get install -y --no-install-recommends sqlite3 age curl \
 && rm -rf /var/lib/apt/lists/*
COPY --chmod=0755 persist.sh gateway-entry.sh /usr/local/bin/
USER gateway
ENTRYPOINT ["/usr/local/bin/gateway-entry.sh"]
