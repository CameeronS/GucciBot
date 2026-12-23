// What the pages of rust/app/ui don't have for a phone: scanning a code, choosing pictures, Android's back button, and hiding
// what a phone hasn't got. It runs before them in the same window, and `guccibotPhone` is what the Rust side calls. A test in
// tests/pages.rs checks that everything it looks for in the pages is still there.
(() => {
  const phone = window.guccibotPhone;
  const invoke = (command, more) => window.__TAURI__.core.invoke(command, more);
  const listen = (event, then) => window.__TAURI__.event.listen(event, ({ payload }) => then(payload));
  const root = () => document.documentElement;

  // MARK: Looks

  const sheet = new CSSStyleSheet();
  sheet.replaceSync(`
    /* There's no microphone or voice yet, and no folder to open. */
    [aria-label="Microphone Settings…"], .row:has(> [aria-label="Set up ElevenLabs"]), .row:has(> [title^="To talk, allow microphone access"]), .row[title^="What GucciBot wrote down"] { display: none !important; }
    .phone-scan { grid-column: 1 / -1; width: 100%; min-height: 44px; }

    /* The camera is behind the page. */
    .scanning, .scanning body { background: transparent !important; }
    .scanning body > * { visibility: hidden !important; }
    .phone-camera { position: fixed; inset: 0; z-index: 2147483647; display: flex; flex-direction: column; align-items: center; justify-content: space-between;
      padding: calc(env(safe-area-inset-top, 0px) + 28px) 24px calc(env(safe-area-inset-bottom, 0px) + 28px); color: #fff; font: 500 17px/1.4 var(--font); text-align: center; text-shadow: 0 1px 6px #000; }
    .phone-camera i { width: min(68vw, 300px); aspect-ratio: 1; border: 3px solid #fff; border-radius: 28px; box-shadow: 0 0 0 200vmax rgb(0 0 0 / .45); }
    .phone-camera :is(p, button) { position: relative; margin: 0; }

    .phone-sheet { position: fixed; inset: auto 0 0; width: auto; max-width: 480px; margin: 0 auto; padding: 10px 10px calc(env(safe-area-inset-bottom, 0px) + 10px); border: 0; background: none; box-shadow: none; }
    .phone-sheet::backdrop { background: rgb(0 0 0 / .4); }
    .phone-sheet p { margin: 0; padding: 14px 18px; font: 400 15px/1.4 var(--font); }
    .phone-sheet div { border-radius: 16px; overflow: hidden; background: light-dark(#fff, #242428); color: light-dark(#111, #f4f4f5); }
    .phone-sheet :is(div, button) + button { border-top: 1px solid light-dark(#0001, #fff1); }
    :is(.phone-sheet, .phone-camera) button { display: block; width: 100%; min-height: 54px; border: 0; background: none; color: inherit; font: 500 17px var(--font); text-align: center; }
    .phone-sheet > button, .phone-camera button { margin-top: 8px; border-radius: 16px; background: light-dark(#fff, #242428); color: light-dark(#111, #f4f4f5); text-shadow: none; }
    :is(.phone-sheet, .phone-camera) button:active { opacity: .6; }
    :is(.phone-sheet, .phone-camera) button:focus-visible { outline: 3px solid #4c8dff; outline-offset: -3px; }`);

  /** The theme the user chose for this phone, and the same for the system's bars on Android. */
  const isDark = matchMedia("(prefers-color-scheme: dark)");
  const wear = (theme) => {
    phone.theme = theme;
    root().style.colorScheme = theme === "system" ? "" : theme;
    const page = document.querySelector(".window");
    if (page) window.GucciBotBars?.wear(getComputedStyle(page, "::before").backgroundColor, theme === "system" ? isDark.matches : theme === "dark");
  };

  // MARK: Asking and telling

  /** Something small at the bottom of the screen. `ways` are its buttons, by what they say. */
  const show = (words, ways, close = "Cancel") => {
    const dialog = document.createElement("dialog"), box = document.createElement("div");
    dialog.className = "phone-sheet";
    dialog.setAttribute("aria-label", words);
    if (!ways.isChoice) box.append(Object.assign(document.createElement("p"), { textContent: words }));
    const end = () => {
      dialog.close();
      dialog.remove();
    };
    const button = (label, then) => {
      const made = Object.assign(document.createElement("button"), { type: "button", textContent: label });
      made.addEventListener("click", () => {
        end();
        then?.();
      });
      return made;
    };
    const left = () => {
      end();
      ways.left?.();
    };
    box.append(...ways.map(([label, then]) => button(label, then)));
    const leave = button(close, ways.left);
    dialog.append(box, leave);
    dialog.addEventListener("cancel", (event) => {
      event.preventDefault();
      left();
    });
    dialog.addEventListener("click", (event) => event.target === dialog && left());
    root().append(dialog);
    dialog.showModal();
  };
  phone.tell = (words) => show(words, [], "OK");

  // MARK: Pictures and files

  const pictures = "image/png,image/jpeg,image/gif,image/webp";
  /** Bigger ones take long over the internet, and a home takes at most 15 MB. */
  const enough = 4_000_000, widest = 3000;

  async function smaller(file) {
    if (file.type === "image/gif" || file.size <= enough && pictures.includes(file.type || "none")) return file;
    const picture = await createImageBitmap(file), scale = Math.min(1, widest / Math.max(picture.width, picture.height));
    const canvas = Object.assign(document.createElement("canvas"), { width: Math.round(picture.width * scale), height: Math.round(picture.height * scale) });
    canvas.getContext("2d").drawImage(picture, 0, 0, canvas.width, canvas.height);
    picture.close();
    const drawn = await new Promise((then) => canvas.toBlob(then, "image/jpeg", 0.88));
    return new File([drawn], `${file.name.replace(/\.[^.]*$/, "")}.jpg`, { type: "image/jpeg" });
  }

  const encoded = (file) => new Promise((then, fail) => {
    const reader = new FileReader();
    reader.onload = () => then(reader.result.slice(reader.result.indexOf(",") + 1));
    reader.onerror = () => fail(reader.error);
    reader.readAsDataURL(file);
  });

  let input;
  /** Has the user choose, and tells Rust what it was, also when it was nothing. */
  phone.choose = (id, kind) => {
    const answer = (files) => invoke("phone_chosen", { id, files }).catch(phone.tell);
    const take = async (files) => {
      try {
        const sent = [];
        for (const it of files) {
          const file = kind === "skill" ? it : await smaller(it);
          sent.push({ name: file.name, data: await encoded(file) });
        }
        await answer(sent);
      } catch {
        await answer([]);
        phone.tell(kind === "skill" ? "That file can’t be read." : "That picture can’t be read.");
      }
    };
    const open = (camera) => {
      input?.remove();
      input = Object.assign(document.createElement("input"), { type: "file", hidden: true, multiple: kind === "pictures" && !camera });
      // Android knows no kind for a skill's file.
      input.accept = kind !== "skill" ? camera ? "image/*" : pictures : phone.isAndroid ? "" : ".md,text/markdown";
      if (camera) input.capture = "environment";
      input.addEventListener("change", () => take([...input.files]));
      input.addEventListener("cancel", () => answer([]));
      root().append(input);
      input.click();
    };
    // An iPhone asks this itself.
    if (kind === "skill" || !phone.isAndroid && /iPhone|iPad/.test(navigator.platform)) return open(false);
    show("Add a picture", Object.assign([["Photo library", () => open(false)], ["Take a photo", () => open(true)]], { isChoice: true, left: () => answer([]) }));
  };

  // MARK: Joining

  /** The field belongs to the page, which only hears of what's typed. */
  const fill = (form, text) => {
    const field = form.elements.joinCode;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(field, text);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  };
  const until = async (find, tries = 40) => {
    for (let i = 0; i < tries; i++) {
      const found = find();
      if (found) return found;
      await new Promise((then) => setTimeout(then, 50));
    }
  };

  const camera = (command, more) => invoke(`plugin:barcode-scanner|${command}`, more);
  let stop = null;
  /** Shows the camera until it sees a code, or nothing when the user leaves. */
  async function see() {
    const over = document.createElement("div"), leave = Object.assign(document.createElement("button"), { type: "button", textContent: "Cancel" });
    over.className = "phone-camera";
    over.append(Object.assign(document.createElement("p"), { textContent: "Point the camera at the picture on your computer" }), document.createElement("i"), leave);
    const left = new Promise((then) => { stop = () => then(null); });
    leave.addEventListener("click", stop);
    root().classList.add("scanning");
    root().append(over);
    leave.focus();
    try {
      // Without a camera Android never answers.
      const seen = camera("scan", { windowed: true, formats: ["QR_CODE"], cameraDirection: "back" }).then(({ content }) => content);
      seen.catch(() => {});
      const found = await Promise.race([seen, left]);
      if (found === null) await camera("cancel");
      return found;
    } finally {
      stop = null;
      over.remove();
      root().classList.remove("scanning");
    }
  }

  async function scan(form) {
    try {
      let { camera: may } = await camera("check_permissions");
      if (may !== "granted") ({ camera: may } = await camera("request_permissions"));
      if (may !== "granted") return show("GucciBot may not use the camera. You can allow it in the phone’s settings, or type the code.", [["Open settings", () => camera("open_app_settings")]]);
      const text = await see();
      if (text === null) return;
      if (!/^guccibot:\/\/join\//i.test(text)) return phone.tell("That isn’t a code from GucciBot. On the computer your bots live on, open Settings → Devices and choose Add a device.");
      fill(form, text);
      // The user pointed at it, so it's joined as if they had pressed the button.
      if (await until(() => !form.querySelector(".primary").disabled)) form.requestSubmit();
    } catch (error) {
      invoke("report", { what: `scanning: ${error}` });
      phone.tell("The camera can’t be used now. You can type the code instead.");
    }
  }

  /** Beside each field for a code. */
  const addScan = () => {
    for (const form of document.querySelectorAll("form.join-home:not(:has(.phone-scan))")) {
      const button = Object.assign(document.createElement("button"), { type: "button", className: "push phone-scan", textContent: "Scan the picture" });
      button.addEventListener("click", () => scan(form));
      form.append(button);
    }
  };

  let offered = null;
  /** A link that opened the app gets into the field. Any website can have one, so joining is up to the user. */
  async function offer(link) {
    if (!link || link === offered) return void (offered = link);
    offered = link;
    const find = () => document.querySelector("form.join-home");
    if (!await until(() => document.querySelector(".window"), 200)) return;
    if (!find()) {
      const devices = [...document.querySelectorAll(".reaching-ways button")].find((it) => it.textContent === "Devices");
      if (devices) devices.click();
      else {
        await window.__TAURI__.event.emit("menu", "settings");
        const entry = await until(() => [...document.querySelectorAll(".app-settings button")].find((it) => it.textContent === "Open Devices"));
        entry?.click();
      }
    }
    const form = await until(find);
    if (!form) return;
    fill(form, link);
    form.scrollIntoView({ block: "center" });
  }

  // MARK: Back

  /** Android's back button closes what's open. Whether there was anything. */
  phone.back = () => {
    if (stop) return stop(), true;
    const dialog = [...document.querySelectorAll("dialog[open]")].at(-1);
    if (dialog) return dialog.dispatchEvent(new Event("cancel", { cancelable: true })), true;
    // The page closes its panels with Escape, and says so.
    if (!(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }))) return true;
    const way = document.querySelector('[aria-label="Close Devices"], .step-back');
    way?.click();
    return !!way;
  };

  // MARK: Start

  const start = () => {
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
    wear(phone.theme);
    isDark.addEventListener("change", () => wear(phone.theme));
    let isWaiting = false;
    new MutationObserver(() => {
      if (isWaiting) return;
      isWaiting = true;
      requestAnimationFrame(() => {
        isWaiting = false;
        addScan();
        if (!phone.isWorn && document.querySelector(".window")) phone.isWorn = !wear(phone.theme);
      });
    }).observe(document.body, { subtree: true, childList: true });
    listen("view", (view) => view && view.theme !== phone.theme && wear(view.theme));
    listen("homes", (homes) => offer(homes?.offered)).then(() => invoke("homes")).then((homes) => offer(homes?.offered));
  };
  if (document.readyState === "loading") addEventListener("DOMContentLoaded", start);
  else start();
})();
