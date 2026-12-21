# The Caddy image of the production stack, with the web admin panel built in:
# Caddy serves this build at https://<JFT_DOMAIN>/admin/ (deploy/Caddyfile)
# next to the API it proxies, so the panel calls /api/v1 on its own origin.
# Built by deploy/install.sh and deploy/update.sh (`docker compose build`).

FROM node:26-alpine AS build
WORKDIR /app
RUN npm install --global pnpm@12.30.1
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY . .
RUN pnpm build

FROM caddy:2
COPY --from=build /app/dist /srv/admin
