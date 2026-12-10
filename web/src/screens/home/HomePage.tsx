import { useEffect, useState } from "react";
import { useLocation } from "react-router";
import { BuiltWith } from "./BuiltWith.tsx";
import { CallToAction, HomeFooter } from "./CallToAction.tsx";
import { FightDemo } from "./FightDemo.tsx";
import { ATTACKS_ID, Attacks } from "./Attacks.tsx";
import { GLOSSARY_ID, Glossary } from "./Glossary.tsx";
import { Hero } from "./Hero.tsx";
import { HowItWorks } from "./HowItWorks.tsx";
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
 * Home (design/DESIGN.md §6.2): hero, how a match works in three steps and a demonstration fight,
 * live preview, stats, round steps,
 * security, the glossary, "Built with" marquee, call-to-action band and footer. The top
 * navigation comes from the marketing layout.
 *
 * The match shown by the hero banner and the preview card is sample data
 * (sampleData.ts); both read the same clock so their scores agree.
 */
export function HomePage() {
  const [sampleMatchClock] = useState(createSampleMatchClock);
  const { hash } = useLocation();

  // The "Glossary" link of the sidebar opens `/#glossary`: scroll to it.
  useEffect(() => {
    for (const id of [GLOSSARY_ID, ATTACKS_ID]) {
      if (hash === `#${id}`) {
        document.getElementById(id)?.scrollIntoView();
      }
    }
  }, [hash]);

  return (
    <SampleMatchClockContext value={sampleMatchClock}>
      <div className={styles.page}>
        <Hero />
        <HowItWorks />
        <FightDemo />
        <LivePreview />
        <StatsRow />
        <RoundSteps />
        <SecurityBlock />
        <Attacks />
        <Glossary />
        <BuiltWith />
        <CallToAction />
        <HomeFooter />
      </div>
    </SampleMatchClockContext>
  );
}
