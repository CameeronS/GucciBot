/** The caller's address, or for IPv6 the network it's in, as one computer there has billions of addresses. */
export function network(address) {
  if (!address.includes(":")) return address;
  const [head, tail] = address.split("::").map((part) => (part ? part.split(":") : []));
  const zeros = tail ? Array(Math.max(0, 8 - head.length - tail.length)).fill("0") : [];
  return [...head, ...zeros, ...(tail ?? [])].slice(0, 4).join(":");
}
