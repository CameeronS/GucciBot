/** Whether `proof`, an Ed25519 public key and its signature, is of `said` and by the home `id`, the SHA-256 of that key. */
export async function isSigned(id, said, proof) {
  const [key, signature] = [proof.slice(0, 32), proof.slice(32)];
  if (hex(await crypto.subtle.digest("SHA-256", key)) !== id) return false;
  try {
    const verifier = await crypto.subtle.importKey("raw", key, "Ed25519", false, ["verify"]);
    return await crypto.subtle.verify("Ed25519", verifier, signature, said);
  } catch {
    return false;
  }
}

export const hex = (bytes) => Array.from(new Uint8Array(bytes), (byte) => byte.toString(16).padStart(2, "0")).join("");
