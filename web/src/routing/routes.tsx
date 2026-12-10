import type { RouteObject } from "react-router";
import { messages } from "../i18n/index.ts";
import { AppLayout, AppLayoutFallback } from "../shell/AppLayout.tsx";
import {
  MarketingLayout,
  MarketingLayoutFallback,
} from "../shell/MarketingLayout.tsx";
import { ErrorPage } from "./ErrorPage.tsx";
import { paths } from "./paths.ts";
import { RootLayout, type ScreenHandle } from "./RootLayout.tsx";

const title = (text: string): ScreenHandle => ({ title: text });

/**
 * The route tree: one route per screen (see paths.ts for the URLs), grouped
 * under the layout that frames it.
 *
 * Every screen lives in its own folder under src/screens/ and is loaded on
 * demand, so its code is downloaded when the user first opens it. Building a
 * screen means replacing the page component in that folder: this file does
 * not change.
 */
export const routes: RouteObject[] = [
  {
    id: "root",
    Component: RootLayout,
    ErrorBoundary: ErrorPage,
    children: [
      {
        id: "marketing",
        Component: MarketingLayout,
        HydrateFallback: MarketingLayoutFallback,
        children: [
          {
            id: "home",
            path: paths.home,
            lazy: async () => ({
              Component: (await import("../screens/home/HomePage.tsx"))
                .HomePage,
            }),
          },
          {
            id: "brand",
            path: paths.brand,
            handle: title(messages.brand.title),
            lazy: async () => ({
              Component: (await import("../screens/brand/BrandPage.tsx"))
                .BrandPage,
            }),
          },
          {
            id: "not-found",
            path: "*",
            handle: title(messages.notFound.title),
            lazy: async () => ({
              Component: (await import("../screens/not-found/NotFoundPage.tsx"))
                .NotFoundPage,
            }),
          },
        ],
      },
      {
        id: "app",
        Component: AppLayout,
        HydrateFallback: AppLayoutFallback,
        children: [
          {
            id: "new-match",
            path: paths.newMatch,
            handle: title(messages.newMatch.title),
            lazy: async () => ({
              Component: (await import("../screens/new-match/NewMatchPage.tsx"))
                .NewMatchPage,
            }),
          },
          {
            id: "live",
            path: paths.live,
            handle: title(messages.live.title),
            lazy: async () => ({
              Component: (await import("../screens/live/LivePage.tsx"))
                .LivePage,
            }),
          },
          {
            id: "results",
            path: `${paths.results}/:tournamentId?`,
            handle: title(messages.results.title),
            lazy: async () => ({
              Component: (await import("../screens/results/ResultsPage.tsx"))
                .ResultsPage,
            }),
          },
          {
            id: "replay",
            path: `${paths.replay}/:roundId?`,
            handle: title(messages.replay.title),
            lazy: async () => ({
              Component: (await import("../screens/replay/ReplayPage.tsx"))
                .ReplayPage,
            }),
          },
          {
            id: "usage",
            path: paths.usage,
            handle: title(messages.usage.title),
            lazy: async () => ({
              Component: (await import("../screens/usage/UsagePage.tsx"))
                .UsagePage,
            }),
          },
          {
            id: "attacks",
            path: paths.attacks,
            handle: title(messages.home.attacks.eyebrow),
            lazy: async () => ({
              Component: (await import("../screens/help/HelpPages.tsx"))
                .AttacksPage,
            }),
          },
          {
            id: "glossary",
            path: paths.glossary,
            handle: title(messages.home.glossary.eyebrow),
            lazy: async () => ({
              Component: (await import("../screens/help/HelpPages.tsx"))
                .GlossaryPage,
            }),
          },
        ],
      },
    ],
  },
];
