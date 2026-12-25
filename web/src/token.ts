/** The token of `latih up`, needed when it listens for other computers. */
import { t } from "./i18n.ts";
import { saveToken } from "./transport.ts";
import { button, field, h } from "./ui.ts";

export function tokenForm(retry: () => void): HTMLElement {
  const input = h("input", { type: "password", autocomplete: "off", attrs: { "data-k": "token" } });
  const save = () => {
    saveToken(input.value.trim());
    retry();
  };
  input.onkeydown = (event) => {
    if (event.key === "Enter") save();
  };
  return h("div", { className: "create" }, field(t("token"), input, t("tokenHint")), button("use-token", t("useToken"), save));
}
