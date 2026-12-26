/** After this long, an open request no longer keeps the container awake. */
export const MAX_REQUEST_MS = 30 * 60_000;

/** Requests whose response has not been sent completely, including streams. */
export class OpenRequests {
  readonly #open = new Set<{ since: number }>();

  /** Returns the function that marks the request as finished. */
  add(): () => void {
    const request = { since: Date.now() };
    this.#open.add(request);
    return () => void this.#open.delete(request);
  }

  keepAwake(): boolean {
    const limit = Date.now() - MAX_REQUEST_MS;
    return [...this.#open].some((request) => request.since > limit);
  }
}

/** Calls `done` once the whole body was sent or the client went away. */
export function whenSent(response: Response, done: () => void): Response {
  if (!response.body) {
    done();
    return response;
  }
  const { readable, writable } = new TransformStream<Uint8Array, Uint8Array>();
  // Whoever reads the body gets the error; here only the end matters.
  response.body.pipeTo(writable).catch(() => {}).finally(done);
  return new Response(readable, response);
}
