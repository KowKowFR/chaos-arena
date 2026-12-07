import { Link } from "react-router";
import { messages } from "../../i18n/index.ts";
import { paths } from "../../routing/paths.ts";
import { Notice } from "../../shell/Notice.tsx";

/** Shown for any address that matches no screen. */
export function NotFoundPage() {
  return (
    <Notice title={messages.notFound.title} text={messages.notFound.text}>
      <Link to={paths.home}>{messages.notFound.backHome}</Link>
    </Notice>
  );
}
