import { DurableObject } from "cloudflare:workers";
import { containerEnv } from "./environment.ts";
import { OpenRequests, whenSent } from "./open-requests.ts";

const PORT = 8080;
const SIGTERM = 15;
const START_MS = 120_000;
const IDLE_MS = 10 * 60_000;
/** The platform stops the container by itself only if the alarm did not. */
const BACKSTOP_MS = 60 * 60_000;
/** Longer than Litestream's 30 seconds for closing the app and copying the last changes. */
const DRAIN_MS = 45_000;

/** Owns the only container: starts it on demand and stops it when nobody uses it. */
export class MyDrawers extends DurableObject<Env> {
  readonly #container: Container;
  readonly #requests = new OpenRequests();
  #ready = false;
  #starting?: Promise<void>;
  #stopping?: Promise<void>;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    const container = ctx.container;
    if (!container) throw new Error("no container is configured for this Durable Object");
    this.#container = container;
    // The container survives a restart of the Durable Object, its timeout does not.
    if (container.running) {
      void ctx.blockConcurrencyWhile(() => container.setInactivityTimeout(BACKSTOP_MS));
    }
  }

  override async fetch(request: Request): Promise<Response> {
    const done = this.#requests.add();
    try {
      // Every request moves the alarm, so it rings only after a quiet period.
      await this.ctx.storage.setAlarm(Date.now() + IDLE_MS);
      const failure = await this.#ensureReady().catch((error: unknown) => error ?? "unknown");
      if (failure) {
        console.error("the container did not start:", failure);
        done();
        return new Response("mydrawers could not start. Please try again in a minute.\n", {
          status: 503,
          headers: { "Retry-After": "60", "Cache-Control": "no-store" },
        });
      }
      const url = new URL(request.url);
      url.protocol = "http:";
      const response = await this.#container.getTcpPort(PORT).fetch(new Request(url, request));
      return whenSent(response, done);
    } catch (error) {
      done();
      throw error;
    }
  }

  override async alarm(): Promise<void> {
    if (!this.#container.running) return;
    if (this.#requests.keepAwake()) {
      await this.ctx.storage.setAlarm(Date.now() + IDLE_MS);
      return;
    }
    await this.#stop();
  }

  async #ensureReady(): Promise<void> {
    // Two containers must never write to the same replica: the old one ends first.
    await this.#stopping;
    if (this.#ready && this.#container.running) return;
    this.#starting ??= this.#start().finally(() => (this.#starting = undefined));
    await this.#starting;
  }

  async #start(): Promise<void> {
    this.#ready = false;
    const env = containerEnv(this.env);
    const image = this.#container.images?.app;
    if (!image) throw new Error("the image `app` is not configured");
    // After a deploy, the container of the previous version is still running.
    if (this.#container.running && (await this.#container.inspect())?.image !== image) {
      await this.#stop();
    }
    if (!this.#container.running) {
      // Litestream needs the Internet access: it talks to the S3 endpoint of the bucket.
      this.#container.start({ image, instance: "basic", enableInternet: true, env });
    }
    await this.#container.setInactivityTimeout(BACKSTOP_MS);
    await this.#waitForHealth();
    this.#ready = true;
  }

  async #waitForHealth(): Promise<void> {
    const app = this.#container.getTcpPort(PORT);
    const deadline = Date.now() + START_MS;
    while (this.#container.running && Date.now() < deadline) {
      try {
        const signal = AbortSignal.timeout(1000);
        const response = await app.fetch("http://container/healthz", { signal });
        await response.body?.cancel();
        if (response.ok) return;
      } catch {
        // Not listening yet: the database may still be on its way from the bucket.
      }
      await scheduler.wait(200);
    }
    throw new Error(this.#container.running ? "not healthy in time" : "the container exited");
  }

  #stop(): Promise<void> {
    this.#stopping ??= this.#drain().finally(() => (this.#stopping = undefined));
    return this.#stopping;
  }

  async #drain(): Promise<void> {
    this.#ready = false;
    const exited = this.#container.monitor().catch((error: unknown) => {
      console.error("the container stopped with an error:", error);
    });
    this.#container.signal(SIGTERM);
    await Promise.race([exited, scheduler.wait(DRAIN_MS)]);
    if (this.#container.running) await this.#container.destroy();
  }
}
