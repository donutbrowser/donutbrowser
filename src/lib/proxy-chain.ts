/** What the choice of a first proxy needs to know of a saved proxy. */
interface ChainedProxy {
  id: string;
  name: string;
  via_proxy_id?: string | null;
}

/** The saved proxies that `proxy` connects through, nearest first. */
export function proxiesBefore<P extends ChainedProxy>(
  proxies: readonly P[],
  proxy: ChainedProxy,
): P[] {
  const byId = new Map(proxies.map((entry) => [entry.id, entry]));
  const before: P[] = [];
  let next = proxy.via_proxy_id;
  while (next && next !== proxy.id) {
    const entry = byId.get(next);
    if (!entry || before.includes(entry)) break;
    before.push(entry);
    next = entry.via_proxy_id;
  }
  return before;
}

/**
 * The saved proxies that every one of `selfIds` can connect through: all but
 * themselves and those that already connect through one of them.
 */
export function firstHopChoices<P extends ChainedProxy>(
  proxies: readonly P[],
  selfIds: readonly string[],
): P[] {
  return proxies.filter(
    (proxy) =>
      !selfIds.includes(proxy.id) &&
      !proxiesBefore(proxies, proxy).some(({ id }) => selfIds.includes(id)),
  );
}

/** The name of a proxy that connects through each saved proxy, by its id. */
export function firstHopUsers(
  proxies: readonly ChainedProxy[],
): Map<string, string> {
  const users = new Map<string, string>();
  for (const { name, via_proxy_id } of proxies) {
    if (via_proxy_id) users.set(via_proxy_id, name);
  }
  return users;
}
