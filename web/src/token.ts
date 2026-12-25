/** The token of `latih up`, needed when it listens for other computers. */
import { t } from "./i18n.ts";
import { saveToken } from "./transport.ts";
import { announce, button, field, h } from "./ui.ts";

/** The latest token was not accepted. */
let refused = false;

/** `retry` asks again and says whether the token is still wanted. */
export function tokenForm(retry: () => Promise<boolean>, draw: () => void): HTMLElement {
  const input = h("input", { type: "password", autocomplete: "off", attrs: { "data-k": "token" } });
  const save = async () => {
    saveToken(input.value.trim());
    refused = await retry();
    draw();
    if (!refused) return;
    announce(t("tokenBad"));
    document.querySelector<HTMLElement>('[data-k="token"]')?.focus();
  };
  input.onkeydown = (event) => {
    if (event.key === "Enter") void save();
  };
  return h(
    "div",
    { className: "create" },
    field(t("token"), input, t("tokenHint"), refused ? t("tokenBad") : undefined),
    button("use-token", t("useToken"), () => void save()),
  );
}
