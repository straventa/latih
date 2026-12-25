import type { App } from "./app.ts";
import { Locked, type Transport } from "./transport.ts";
import type { Command, Outcome, View } from "./types.ts";

/** The view of the simulator, fetched again while a screen is open. */
export type Live = {
  view: View | null;
  /** Why the latest fetch or command failed. */
  loadError: string | null;
  commandError: string | null;
  /** The latest fetch needs the token of `latih up`. */
  locked: boolean;
  transport: Transport | null;
  run(command: Command): Promise<Outcome | null>;
  /** Does anything else that changes the simulator. */
  act<T>(change: (transport: Transport) => Promise<T>): Promise<T | null>;
  refresh(): Promise<void>;
  stop(): void;
};

/** `changed` is called when what is shown differs, `tick` on every fetch. */
export function live(app: App, changed: () => void, tick: (view: View) => void = () => {}): Live {
  let last = "";
  let timer: ReturnType<typeof setTimeout> | undefined;
  let stopped = false;
  const state: Live = {
    view: null,
    loadError: null,
    commandError: null,
    locked: false,
    transport: null,
    run: (command) => state.act((transport) => transport.command(command)),
    async act<T>(change: (transport: Transport) => Promise<T>) {
      state.commandError = null;
      let outcome: T | null = null;
      try {
        outcome = await change(state.transport!);
      } catch (error) {
        state.commandError = (error as Error).message;
      }
      last = "";
      await state.refresh();
      return outcome;
    },
    async refresh() {
      clearTimeout(timer);
      try {
        state.transport ??= await app.transport();
        const view = await state.transport.view();
        if (stopped) return;
        state.view = view;
        state.loadError = null;
        state.locked = false;
        tick(view);
      } catch (error) {
        state.loadError = (error as Error).message;
        state.locked = error instanceof Locked;
      }
      if (stopped) return;
      const shown = JSON.stringify([state.loadError, state.view && { ...state.view, now: "" }]);
      if (shown !== last) {
        last = shown;
        changed();
      }
      clearTimeout(timer);
      timer = setTimeout(() => void state.refresh(), 1000);
    },
    stop() {
      stopped = true;
      clearTimeout(timer);
    },
  };
  void state.refresh();
  return state;
}
