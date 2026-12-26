// The few parts of the Workers runtime that the code under test needs, for Node.
import { registerHooks } from "node:module";
import { scheduler } from "node:timers/promises";

const WORKERS = `export class DurableObject {
  constructor(ctx, env) { this.ctx = ctx; this.env = env; }
}`;

registerHooks({
  resolve: (specifier, context, next) =>
    specifier === "cloudflare:workers"
      ? { url: `data:text/javascript,${encodeURIComponent(WORKERS)}`, shortCircuit: true }
      : next(specifier, context),
});
Object.assign(globalThis, { scheduler });
