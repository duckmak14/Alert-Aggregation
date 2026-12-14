# --------- deps stage ---------
FROM node:26-alpine AS deps
WORKDIR /app
# Node >= 25 không còn kèm corepack nên cài pnpm trực tiếp qua npm.
RUN npm install -g pnpm@10 --no-fund --no-audit
COPY package.json pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile --ignore-scripts

# --------- builder stage ---------
FROM node:26-alpine AS builder
WORKDIR /app
RUN npm install -g pnpm@10 --no-fund --no-audit
COPY --from=deps /app/node_modules ./node_modules
COPY . .

# /api/* được Next rewrites chuyển sang BACKEND_URL (ghi vào routes-manifest lúc build).
ARG BACKEND_URL=http://alert-api:5000
ARG NEXT_PUBLIC_AUTH_SKIP=false
ENV BACKEND_URL=$BACKEND_URL
ENV NEXT_PUBLIC_AUTH_SKIP=$NEXT_PUBLIC_AUTH_SKIP

RUN pnpm build

# --------- runner stage ---------
FROM node:26-alpine AS runner
WORKDIR /app
ENV NODE_ENV=production

# Không chạy bằng root (OpenShift còn tự gán UID ngẫu nhiên).
RUN addgroup --system --gid 1001 nodejs && \
    adduser --system --uid 1001 nextjs
USER nextjs

COPY --from=builder --chown=nextjs:nodejs /app/package.json ./
COPY --from=builder --chown=nextjs:nodejs /app/next.config.mjs ./
COPY --from=builder --chown=nextjs:nodejs /app/.next ./.next
COPY --from=builder --chown=nextjs:nodejs /app/node_modules ./node_modules
COPY --from=builder --chown=nextjs:nodejs /app/public ./public

EXPOSE 3000
CMD ["node_modules/.bin/next", "start", "-p", "3000"]
