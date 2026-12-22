# Use Outlook

Your bots can look things up in your Outlook mail and calendar, and prepare emails and events for you. It works with
Microsoft 365 accounts from work or school and with personal ones such as outlook.com. Claude Code has to be installed and
signed in, because it reads what's found. That goes to Anthropic, under your Claude plan.

**This hasn't been tried with a real Microsoft account yet.** See [what hasn't been tested](#what-hasnt-been-tested).

## Connect

Open **Plugins → Outlook** and choose **Connect**. If GucciBot asks for an **Application (client) ID**, follow
[the steps below](#make-your-own-app-at-microsoft) first. Your browser opens. Sign in, look at what GucciBot asks for and
accept it.

GucciBot starts with reading only. To let it send emails and add events as well, choose that in Plugins. Your browser opens
again for the extra permissions. You can go back to reading only at any time, without signing in.

Then ask a bot: "What did Anna write about Friday?", "When am I free next week?" or "Put lunch with Anna in on Thursday at
12:30." Answers, emails and events appear in the chat. An email only goes out when you click **Send**, and an event is only
added when you click **Add**. Microsoft then invites the guests on the card by email. GucciBot can't change or delete events
in Outlook, and can't move or delete mail.

Without Outlook, a bot that may use your whole Notion looks in your Notion Calendar and adds events there.

## Make your own app at Microsoft

You do this once, and only if your copy of GucciBot doesn't bring an ID of its own. The app is only a name that Microsoft
knows GucciBot by. It has no secret, and it can't read anything by itself.

1. Sign in to the [Microsoft Entra admin center](https://entra.microsoft.com) and open **App registrations**. Choose
   **New registration**. A personal account needs a directory of its own first, which comes with a free
   [Azure account](https://azure.microsoft.com/free).
2. Enter a name, such as GucciBot.
3. Under **Supported account types**, choose **Any Entra ID Tenant + Personal Microsoft accounts**. With any other choice,
   GucciBot's sign-in page refuses accounts.
4. Under **Redirect URI**, choose **Public client/native (mobile & desktop)**, not **Web** and not **Single-page
   application**. Enter exactly `http://localhost`, without a port or a slash at the end.
5. Choose **Register**.
6. Leave everything else as it is. GucciBot doesn't need **Allow public client flows**, a client secret or a certificate.
7. On **Overview**, copy the **Application (client) ID** and paste it in GucciBot under **Plugins → Outlook**. It isn't
   secret.

If you registered the app without that address, add it under **Manage → Authentication**. Choose **Add Redirect URI** (or
**Add a platform**) and **Mobile and desktop applications**, enter it under **Custom redirect URIs** and choose **Configure**.

You don't have to add anything under **API permissions**. GucciBot asks for what it needs when you sign in.

## What GucciBot asks for

| Permission | When | Why |
| --- | --- | --- |
| `offline_access` | always | Stays signed in after you close the browser. |
| `User.Read` | always | Shows whose account it is, and writes your address on emails. |
| `Mail.Read` | always | Finds mail for a question, and new mail from the senders you chose. |
| `Calendars.Read` | always | Shows what's on your calendar. |
| `Mail.Send` | when you allow changes | Sends the email on a card after you click **Send**. |
| `Calendars.ReadWrite` | when you allow changes | Adds the event on a card after you click **Add**. Microsoft's permission also covers changing and deleting events, which GucciBot never does. |

They only reach your own account. Back on reading only, GucciBot asks Microsoft for tokens with the first four and refuses to
send or add. Microsoft may still list the other two until you remove the access there.

**Work and school accounts:** your organization can decide that an admin has to approve apps. The browser then says that you
need admin approval. Ask your admin to approve the Application (client) ID with the permissions above.

## Take the access away

**Disconnect** in Plugins deletes the sign-in from this computer. Microsoft has no way for an app to end just its own access,
so also remove GucciBot there:

- Personal account: open [the apps you gave access](https://account.live.com/consent/Manage), choose the app and remove it.
- An app you made yourself: delete it under **App registrations** in the
  [Entra admin center](https://entra.microsoft.com).
- Somebody else's app with a work or school account: ask your admin to
  [remove the permissions](https://learn.microsoft.com/en-us/entra/identity/enterprise-apps/manage-application-permissions).
  If the app is listed in [My Apps](https://myapps.microsoft.com), you can
  [do it yourself](https://support.microsoft.com/en-US/accounts-billing/work-school/edit-or-revoke-application-permissions-in-the-my-apps-portal).

## What stays private

It's the same as with Gmail. Bots never see your mail or your calendar. They order a look, a separate Claude Code without any
tools reads what was found, and only you see the answer. You can keep a bot from using Outlook at all in Plugins.

The sign-in is in macOS Keychain or Windows Credential Manager. GucciBot's settings file has the Application (client) ID, your
choices with the senders you watch, and Microsoft's ids of new mail you were told about. It has no mail and no token.

## For maintainers: bring an ID along

A build with an ID needs no setup from its users. Register one app as above, then add its Application (client) ID to the GitHub
repository under **Settings → Secrets and variables → Actions → Variables** as `OUTLOOK_CLIENT_ID`. The Build workflow passes it
on as `GUCCIBOT_OUTLOOK_CLIENT_ID`. For a build on your own computer, set that variable yourself. Without it, or with something
that isn't an ID, the app asks each user for theirs. An ID that a user enters goes before the build's.

People from other organizations see the app as unverified until its publisher is
[verified](https://learn.microsoft.com/en-us/entra/identity-platform/publisher-verification-overview), and many organizations
only let users approve verified ones.

## What hasn't been tested

The tests use a stand-in for Microsoft (`rust/home/src/mail/outlook/fake.rs`) that follows Microsoft's documentation. Still to
be tried with real accounts, one personal and one from work:

- the whole sign-in in a browser, the extra permissions, and an organization that wants an admin's approval
- whether an email sent as MIME keeps its place in the conversation, and lands in **Sent Items**
- all-day events and time zones, and whether Microsoft knows every time zone by the name that the computer gives
- searches with dates, such as `received>=2026-12-15`

## Where Microsoft documents this

- [Redirect addresses](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url): the port of `http://localhost` is
  ignored. A desktop app that uses the browser [registers exactly that](https://learn.microsoft.com/en-us/entra/identity-platform/scenario-desktop-app-registration).
- [Signing in with a code and PKCE](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow), and
  [refresh tokens](https://learn.microsoft.com/en-us/entra/identity-platform/refresh-tokens), which are replaced each time and
  last 90 days.
- [Searching](https://learn.microsoft.com/en-us/graph/search-query-parameter) and the
  [KQL](https://learn.microsoft.com/en-us/sharepoint/dev/general-development/keyword-query-language-kql-syntax-reference) it takes.
- [Listing mail](https://learn.microsoft.com/en-us/graph/api/user-list-messages) and
  [the calendar](https://learn.microsoft.com/en-us/graph/api/user-list-calendarview), as text and in UTC.
- [Sending a MIME message](https://learn.microsoft.com/en-us/graph/api/user-sendmail).
- [Adding an event](https://learn.microsoft.com/en-us/graph/api/user-post-events), its
  [fields](https://learn.microsoft.com/en-us/graph/api/resources/event) and its
  [time zones](https://learn.microsoft.com/en-us/graph/api/resources/datetimetimezone).
- [Too many requests](https://learn.microsoft.com/en-us/graph/throttling). GucciBot doesn't try again by itself and says so.
- [Permissions](https://learn.microsoft.com/en-us/graph/permissions-reference).
