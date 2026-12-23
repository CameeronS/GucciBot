/** Where Resend takes mails. Another service with the same API works too, with its address in `MAIL_URL`. */
const RESEND = "https://api.resend.com/emails";

/**
 * Sends one mail, `{to, subject, text}`, and says whether that worked. Nothing when no way to send is set up. With
 * `MAIL_URL` "console" it writes the mail to the console, and only on this computer: `host` is what the Worker is called by.
 */
export function mailer(env, host) {
  if (env.MAIL_URL === "console") {
    if (!["localhost", "127.0.0.1"].includes(host)) return null;
    return async ({ to, subject, text }) => {
      console.log(`Mail to ${to}: ${subject}\n${text}`);
      return true;
    };
  }
  if (!env.MAIL_KEY || !env.MAIL_FROM) return null;
  return async ({ to, subject, text }) => {
    // Resend refuses callers without a name.
    const headers = { Authorization: `Bearer ${env.MAIL_KEY}`, "Content-Type": "application/json", "User-Agent": "guccibot-relay" };
    const body = JSON.stringify({ from: env.MAIL_FROM, to: [to], subject, text });
    try {
      const answer = await fetch(env.MAIL_URL ?? RESEND, { method: "POST", headers, body, redirect: "manual", signal: AbortSignal.timeout(10_000) });
      await answer.body?.cancel();
      return answer.ok;
    } catch {
      return false;
    }
  };
}
