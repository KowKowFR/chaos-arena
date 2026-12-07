import { useState } from "react";
import { BuiltWith } from "./BuiltWith.tsx";
import { CallToAction, HomeFooter } from "./CallToAction.tsx";
import { Hero } from "./Hero.tsx";
import styles from "./HomePage.module.css";
import { LivePreview } from "./LivePreview.tsx";
import { RoundSteps } from "./RoundSteps.tsx";
import { SecurityBlock } from "./SecurityBlock.tsx";
import { StatsRow } from "./StatsRow.tsx";
import {
  createSampleMatchClock,
  SampleMatchClockContext,
} from "./useSampleMatch.ts";

/**
 * Home (design/DESIGN.md §6.2): hero, live preview, stats, round steps,
 * security, "Built with" marquee, call-to-action band and footer. The top
 * navigation comes from the marketing layout.
 *
 * The match shown by the hero banner and the preview card is sample data
 * (sampleData.ts); both read the same clock so their scores agree.
 */
export function HomePage() {
  const [sampleMatchClock] = useState(createSampleMatchClock);

  return (
    <SampleMatchClockContext value={sampleMatchClock}>
      <div className={styles.page}>
        <Hero />
        <LivePreview />
        <StatsRow />
        <RoundSteps />
        <SecurityBlock />
        <BuiltWith />
        <CallToAction />
        <HomeFooter />
      </div>
    </SampleMatchClockContext>
  );
}
