import { messages } from "../i18n/index.ts";
import { Notice } from "../shell/Notice.tsx";
import { paths } from "./paths.ts";

/**
 * Replaces the whole page when a screen throws while rendering or when its
 * code cannot be downloaded (network failure, or a tab left open across a
 * deployment). Both ways out reload the document, which also fetches the
 * current build.
 */
export function ErrorPage() {
  return (
    <main>
      <Notice title={messages.error.title} text={messages.error.text}>
        <button type="button" onClick={() => window.location.reload()}>
          {messages.error.reload}
        </button>
        <a href={paths.home}>{messages.error.backHome}</a>
      </Notice>
    </main>
  );
}
