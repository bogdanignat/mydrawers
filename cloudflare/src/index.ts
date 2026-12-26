export { MyDrawers } from "./container.ts";

export default {
  async fetch(request, env) {
    // One address only: this also keeps passwords and tokens off plain http.
    const url = new URL(request.url);
    const { origin } = new URL(env.MYDRAWERS_PUBLIC_URL);
    if (url.origin !== origin) {
      return Response.redirect(origin + url.pathname + url.search, 308);
    }
    // Always the same name: one Durable Object, one container, one writer.
    return env.MYDRAWERS.getByName("singleton").fetch(request);
  },
} satisfies ExportedHandler<Env>;
