ARG PLAYWRIGHT_VERSION=1.52.0
FROM mcr.microsoft.com/playwright:v${PLAYWRIGHT_VERSION}-noble

ENV PLAYWRIGHT_BROWSERS_PATH=/ms-playwright \
    PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1

WORKDIR /app

COPY package.json package-lock.json ./
RUN npm ci --omit=dev --no-audit --no-fund

COPY server.js handoff.js effects.js ./

ENV NODE_ENV=production \
    PORT=8091 \
    HOME=/tmp

USER pwuser
EXPOSE 8091

CMD ["node", "server.js"]
