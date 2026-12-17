// SPDX-License-Identifier: AGPL-3.0-only
// Vernam hosted push gateway on Cloudflare: one Worker, one singleton Container.
//
//   push.vernam.chat -> PushGateway container (services/push-gateway, port 8080)
//
// Vernam runs no hosted MollySocket (2026-12-11): it would hold every user's Signal
// linked-device credentials. Users may point the app at a MollySocket they host themselves;
// that MollySocket can push through this gateway.
//
// The container stays up all the time: the gateway would lose its database on every sleep. A
// cron trigger (every minute) starts it again after a host restart or a crash. Its SQLite
// database survives restarts through containers/persist.sh, which saves an age-encrypted
// snapshot through the outbound handler below into R2. README.md has the cost, the limits and
// the rollback.

import { Container, ContainerProxy, type OutboundHandlerContext } from "@cloudflare/containers";

export { ContainerProxy };

interface Env {
  GATEWAY: DurableObjectNamespace<PushGateway>;
  STATE: R2Bucket;
  GATEWAY_HOST: string;
  // vars (wrangler.jsonc)
  PUSH_GATEWAY_DRY_RUN: string;
  PUSH_GATEWAY_ALLOWED_TOPICS: string;
  PUSH_GATEWAY_ALLOWED_APP_IDS: string;
  PUSH_GATEWAY_APNS_KEY_ID?: string;
  PUSH_GATEWAY_APNS_TEAM_ID?: string;
  PUSH_GATEWAY_RETENTION_DAYS: string;
  PUSH_GATEWAY_SOURCE_URL: string;
  // secrets (wrangler secret put)
  STATE_AGE_IDENTITY: string;
  APNS_P8?: string;
  FCM_SERVICE_ACCOUNT_JSON?: string;
}

const SINGLETON = "main";
const INSTANCE_RE = /^[A-Za-z0-9_-]{8,64}$/;
const MAX_STATE_BYTES = 64 * 1024 * 1024;

/**
 * http://state.internal/db from inside a container. GET restores the snapshot and makes the
 * caller's instance id the owner; PUT saves it, but only from the owner. The key is the
 * container class.
 */
async function stateHandler(req: Request, env: Env, ctx: OutboundHandlerContext): Promise<Response> {
  const instance = req.headers.get("x-state-instance") ?? "";
  if (!INSTANCE_RE.test(instance)) return new Response("bad instance id\n", { status: 400 });
  const blobKey = `${ctx.className}/db.age`;
  const ownerKey = `${ctx.className}/owner`;
  if (req.method === "GET") {
    await env.STATE.put(ownerKey, instance);
    const obj = await env.STATE.get(blobKey);
    return obj ? new Response(obj.body) : new Response("no snapshot\n", { status: 404 });
  }
  if (req.method === "PUT") {
    const owner = await (await env.STATE.get(ownerKey))?.text();
    if (owner !== instance) return new Response("not the owner\n", { status: 409 });
    const body = await req.arrayBuffer();
    if (body.byteLength === 0 || body.byteLength > MAX_STATE_BYTES) {
      return new Response("bad size\n", { status: 413 });
    }
    await env.STATE.put(blobKey, body);
    return new Response(null, { status: 204 });
  }
  return new Response("method not allowed\n", { status: 405 });
}

/** A container that never sleeps on its own; the cron calls keepWarm() every minute. */
abstract class AlwaysOn extends Container<Env> {
  sleepAfter = "1h";
  enableInternet = true;

  // The default stops the container. Not stopping renews the activity timer instead.
  override async onActivityExpired(): Promise<void> {
    this.renewActivityTimeout();
  }

  override onStart(): void {
    console.log(`${this.constructor.name}: container started`);
    this.ctx.waitUntil(this.configHash().then((h) => this.ctx.storage.put("started-config", h)));
  }

  /** SHA-256 of what the container is started with (vars and secrets, never logged). */
  private async configHash(): Promise<string> {
    const data = new TextEncoder().encode(JSON.stringify(this.envVars ?? {}));
    const digest = await crypto.subtle.digest("SHA-256", data);
    return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
  }

  override onStop(params: unknown): void {
    console.log(`${this.constructor.name}: container stopped ${JSON.stringify(params)}`);
  }

  override onError(error: unknown): void {
    console.error(`${this.constructor.name}: container error ${String(error)}`);
  }

  /**
   * Called by the cron: start the container if it is down; report the state.
   * A Worker deploy or `wrangler secret put` does not restart a running container, so it keeps
   * its old environment. When the vars or secrets differ from the ones it started with, stop it
   * (SIGTERM: persist.sh saves the database first); the next cron run, or the next request,
   * starts it with the new ones.
   */
  async keepWarm(): Promise<string> {
    const before = (await this.getState()).status;
    if (before === "healthy") {
      const started = await this.ctx.storage.get<string>("started-config");
      if (started !== (await this.configHash())) {
        await this.stop();
        return "healthy -> stopping (config changed)";
      }
      this.renewActivityTimeout();
      return before;
    }
    await this.startAndWaitForPorts();
    return `${before} -> ${(await this.getState()).status}`;
  }
}

export class PushGateway extends AlwaysOn {
  defaultPort = 8080;
  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    const vars: Record<string, string> = {
      PUSH_GATEWAY_LISTEN: "0.0.0.0:8080",
      PUSH_GATEWAY_PUBLIC_URL: `https://${env.GATEWAY_HOST}`,
      PUSH_GATEWAY_DB: "/data/push-gateway.sqlite",
      PUSH_GATEWAY_DRY_RUN: env.PUSH_GATEWAY_DRY_RUN,
      PUSH_GATEWAY_ALLOWED_TOPICS: env.PUSH_GATEWAY_ALLOWED_TOPICS,
      PUSH_GATEWAY_ALLOWED_APP_IDS: env.PUSH_GATEWAY_ALLOWED_APP_IDS,
      PUSH_GATEWAY_RETENTION_DAYS: env.PUSH_GATEWAY_RETENTION_DAYS,
      PUSH_GATEWAY_SOURCE_URL: env.PUSH_GATEWAY_SOURCE_URL,
      RUST_LOG: "info",
      STATE_AGE_IDENTITY: env.STATE_AGE_IDENTITY,
    };
    // Optional: present only once the keys exist (README.md, "Adding APNs and FCM").
    for (const k of ["PUSH_GATEWAY_APNS_KEY_ID", "PUSH_GATEWAY_APNS_TEAM_ID", "APNS_P8", "FCM_SERVICE_ACCOUNT_JSON"] as const) {
      const v = env[k];
      if (v) vars[k] = v;
    }
    this.envVars = vars;
  }
}

// The library keeps outbound handlers in a registry keyed by class name, filled by the
// `static set outboundByHost` accessor. Assign, do not declare: a `static outboundByHost = ...`
// class field defines an own property, skips the setter, and the proxy then finds no handler
// and sends http://state.internal to the internet (530). Each concrete class needs its own.
PushGateway.outboundByHost = { "state.internal": stateHandler };

// Headers that carry the client's address. The gateway logs no IPs; do not hand them any.
const CLIENT_HEADERS = [
  "cf-connecting-ip",
  "cf-connecting-ipv6",
  "cf-ipcountry",
  "cf-ray",
  "true-client-ip",
  "x-forwarded-for",
  "x-real-ip",
];
const MAX_BODY = 64 * 1024;

function forward(request: Request): Request {
  const headers = new Headers(request.headers);
  for (const h of CLIENT_HEADERS) headers.delete(h);
  return new Request(request, { headers });
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const host = new URL(request.url).hostname.toLowerCase();
    const len = Number(request.headers.get("content-length") ?? "0");
    if (len > MAX_BODY) return new Response("payload too large\n", { status: 413 });
    if (host !== env.GATEWAY_HOST) return new Response("not found\n", { status: 404 });
    return env.GATEWAY.getByName(SINGLETON).fetch(forward(request));
  },

  async scheduled(_event: ScheduledController, env: Env): Promise<void> {
    let g: string;
    try {
      g = await env.GATEWAY.getByName(SINGLETON).keepWarm();
    } catch (e) {
      g = `error: ${String(e)}`;
    }
    if (g !== "healthy") console.log(`keepWarm gateway=${g}`);
  },
} satisfies ExportedHandler<Env>;
