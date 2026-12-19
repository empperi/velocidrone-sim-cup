import { describe, expect, it } from 'vitest';
import {
  durationMs,
  FakeClock,
  formatElapsedMicros,
  formatElapsedSeconds,
  formatRaceTimeMs,
  unixMicros,
} from '../src/clock';
import {
  computeCupStandings,
  pointsForRaceStanding,
  resolveCanonicalPilot,
  selectCountedScores,
  type RaceArchiveEntry,
} from '../src/cup-aggregator/aggregate';
import type { CupConfig } from '../src/generated/CupConfig';
import type { EventResult } from '../src/generated/EventResult';
import type { OverallStanding } from '../src/generated/OverallStanding';

function makeCupConfig(overrides: Partial<CupConfig> = {}): CupConfig {
  return {
    cupId: 'test-cup',
    title: 'Test Cup',
    pointsByOverallRank: [25, 20, 16, 13],
    participationPoints: 2,
    dropWorstNRaces: 0,
    timeTrialFirstBonus: 1,
    pilotAliases: {},
    ...overrides,
  };
}

function makeRace(
  raceSlug: string,
  overallStandings: readonly OverallStanding[],
  completedAt = 1_700_000_000_000_000,
): RaceArchiveEntry {
  const result: EventResult = {
    schemaVersion: 1,
    event: {
      eventId: raceSlug,
      title: `Event ${raceSlug}`,
      trackName: 'Test Track',
      finals: {
        targetGroupSize: 4,
        heatsPerFinal: 3,
        pointsTable: [10, 8, 6, 4],
        tieBreakByTimeTrialRank: true,
      },
    },
    completedAt,
    timeTrials: [],
    finals: [],
    overallStandings: [...overallStandings],
  };
  return { raceSlug, result };
}

describe('Clock & Time Formatters', () => {
  it('advances FakeClock deterministically and formats race times', () => {
    const clock = new FakeClock(unixMicros(1_000_000));
    expect(clock.now()).toBe(1_000_000);
    clock.advanceMs(durationMs(250));
    expect(clock.now()).toBe(1_250_000);

    expect(formatRaceTimeMs(23_456)).toBe('23.456s');
    expect(formatRaceTimeMs(83_456)).toBe('1:23.456');
    expect(formatRaceTimeMs(-5)).toBe('--');
    expect(formatElapsedSeconds(23_456)).toBe('23.46s');
    expect(formatElapsedMicros(54_120_000)).toBe('54.120s');
  });
});

describe('computeCupStandings', () => {
  it('handles zero races with an empty standings list', () => {
    const summary = computeCupStandings(makeCupConfig(), []);
    expect(summary.races).toHaveLength(0);
    expect(summary.standings).toHaveLength(0);
  });

  it('assigns table points, participation floor, and timeTrialFirstBonus', () => {
    const config = makeCupConfig({ pointsByOverallRank: [25, 20], participationPoints: 3, timeTrialFirstBonus: 2 });
    const first = pointsForRaceStanding(config, {
      overallRank: 1,
      pilotName: 'Alpha',
      uid: 1,
      timeTrialRank: 2,
      finalReached: 0,
      finalPoints: 28,
      bestRaceLapMs: null,
    });
    const fourthWithTt = pointsForRaceStanding(config, {
      overallRank: 4,
      pilotName: 'Beta',
      uid: 2,
      timeTrialRank: 1,
      finalReached: 0,
      finalPoints: 12,
      bestRaceLapMs: null,
    });

    expect(first).toEqual({ rankPoints: 25, ttBonusPoints: 0, totalRacePoints: 25 });
    expect(fourthWithTt).toEqual({ rankPoints: 3, ttBonusPoints: 2, totalRacePoints: 5 });
  });

  it('drops worst N races once total season races exceed dropWorstNRaces', () => {
    const selection = selectCountedScores([25, 10, 20], 1);
    expect(selection.counted).toEqual([25, 20]);
    expect(selection.dropped).toEqual([10]);

    const config = makeCupConfig({ dropWorstNRaces: 1, timeTrialFirstBonus: 0 });
    const r1 = makeRace('01-r1', [
      { overallRank: 1, pilotName: 'Alpha', uid: 1, timeTrialRank: 1, finalReached: 0, finalPoints: 30, bestRaceLapMs: null },
      { overallRank: 2, pilotName: 'Beta', uid: 2, timeTrialRank: 2, finalReached: 0, finalPoints: 20, bestRaceLapMs: null },
    ]);
    const r2 = makeRace('02-r2', [
      { overallRank: 4, pilotName: 'Alpha', uid: 1, timeTrialRank: 4, finalReached: 0, finalPoints: 10, bestRaceLapMs: null },
      { overallRank: 1, pilotName: 'Beta', uid: 2, timeTrialRank: 1, finalReached: 0, finalPoints: 30, bestRaceLapMs: null },
    ]);
    const summary = computeCupStandings(config, [r1, r2]);
    const beta = summary.standings.find((p) => p.pilotName === 'Beta');
    const alpha = summary.standings.find((p) => p.pilotName === 'Alpha');

    expect(beta?.countedPoints).toBe(25);
    expect(beta?.rawPoints).toBe(45);
    expect(beta?.droppedRacesCount).toBe(1);
    expect(alpha?.countedPoints).toBe(25);
    expect(alpha?.droppedRacesCount).toBe(1);
    expect(summary.standings[0]?.pilotName).toBe('Beta');
  });

  it('breaks ties by (1) points DESC, (2) finish rank histogram DESC, (3) most recent race rank ASC', () => {
    const config = makeCupConfig({
      pointsByOverallRank: [20, 15, 15, 10],
      dropWorstNRaces: 0,
      timeTrialFirstBonus: 0,
    });
    const r1 = makeRace('01-r1', [
      { overallRank: 1, pilotName: 'WinsMore', uid: 1, timeTrialRank: 1, finalReached: 0, finalPoints: 28, bestRaceLapMs: null },
      { overallRank: 2, pilotName: 'ConsistentA', uid: 2, timeTrialRank: 2, finalReached: 0, finalPoints: 24, bestRaceLapMs: null },
      { overallRank: 3, pilotName: 'ConsistentB', uid: 3, timeTrialRank: 3, finalReached: 0, finalPoints: 20, bestRaceLapMs: null },
      { overallRank: 4, pilotName: 'FourthInR1', uid: 4, timeTrialRank: 4, finalReached: 0, finalPoints: 12, bestRaceLapMs: null },
    ]);
    const r2 = makeRace('02-r2', [
      { overallRank: 2, pilotName: 'ConsistentB', uid: 3, timeTrialRank: 2, finalReached: 0, finalPoints: 24, bestRaceLapMs: null },
      { overallRank: 3, pilotName: 'ConsistentA', uid: 2, timeTrialRank: 3, finalReached: 0, finalPoints: 20, bestRaceLapMs: null },
      { overallRank: 4, pilotName: 'WinsMore', uid: 1, timeTrialRank: 4, finalReached: 0, finalPoints: 12, bestRaceLapMs: null },
    ]);

    const summary = computeCupStandings(config, [r1, r2]);
    expect(summary.standings.map((p) => p.pilotName)).toEqual([
      'WinsMore',
      'ConsistentB',
      'ConsistentA',
      'FourthInR1',
    ]);
    expect(summary.standings[0]?.countedPoints).toBe(30);
    expect(summary.standings[1]?.countedPoints).toBe(30);
    expect(summary.standings[2]?.countedPoints).toBe(30);
  });

  it('sorts non-zero-padded race slugs chronologically by completedAt for display and tie-breaks', () => {
    const config = makeCupConfig({
      pointsByOverallRank: [20, 10],
      dropWorstNRaces: 0,
      timeTrialFirstBonus: 0,
    });
    const race2 = makeRace(
      'race-2',
      [
        { overallRank: 1, pilotName: 'Alpha', uid: 1, timeTrialRank: 1, finalReached: 0, finalPoints: 20, bestRaceLapMs: null },
        { overallRank: 2, pilotName: 'Beta', uid: 2, timeTrialRank: 2, finalReached: 0, finalPoints: 10, bestRaceLapMs: null },
      ],
      1_700_000_000_000_000,
    );
    const race10 = makeRace(
      'race-10',
      [
        { overallRank: 1, pilotName: 'Beta', uid: 2, timeTrialRank: 1, finalReached: 0, finalPoints: 20, bestRaceLapMs: null },
        { overallRank: 2, pilotName: 'Alpha', uid: 1, timeTrialRank: 2, finalReached: 0, finalPoints: 10, bestRaceLapMs: null },
      ],
      1_700_001_000_000_000,
    );

    const summary = computeCupStandings(config, [race10, race2]);
    expect(summary.races.map((r) => r.raceSlug)).toEqual(['race-2', 'race-10']);
    expect(summary.standings.map((p) => p.pilotName)).toEqual(['Beta', 'Alpha']);
    expect(summary.standings[0]?.mostRecentRank).toBe(1);
    expect(summary.standings[0]?.raceResults.map((r) => r.raceSlug)).toEqual(['race-2', 'race-10']);
  });

  it('merges pilot entries across races when uid is known in one race and null in another', () => {
    const config = makeCupConfig({
      pointsByOverallRank: [25, 20],
      dropWorstNRaces: 0,
      timeTrialFirstBonus: 0,
    });
    const r1 = makeRace(
      'round-1',
      [{ overallRank: 1, pilotName: 'VortexFPV', uid: null, timeTrialRank: 1, finalReached: 0, finalPoints: 10, bestRaceLapMs: null }],
      1_700_000_000_000_000,
    );
    const r2 = makeRace(
      'round-2',
      [{ overallRank: 2, pilotName: ' vortexfpv ', uid: 1001, timeTrialRank: 2, finalReached: 0, finalPoints: 8, bestRaceLapMs: null }],
      1_700_001_000_000_000,
    );

    const summary = computeCupStandings(config, [r1, r2]);
    expect(summary.standings).toHaveLength(1);
    expect(summary.standings[0]?.pilotKey).toBe('uid:1001');
    expect(summary.standings[0]?.uid).toBe(1001);
    expect(summary.standings[0]?.racesEntered).toBe(2);
    expect(summary.standings[0]?.countedPoints).toBe(45);
  });

  it('resolves canonical names with uid precedence, trimmed case-insensitive match, and empty-target ignore', () => {
    const aliases = {
      'uid:10': '  FromUid  ',
      oldname: 'FromName',
      '  spacedalias  ': '  TrimmedTarget  ',
      empty: '   ',
      'uid:20': '   ',
      fallbackname: 'NameAfterEmptyUid',
    };

    expect(resolveCanonicalPilot('OldName', 10, aliases)).toBe('FromUid');
    expect(resolveCanonicalPilot(' OLDNAME ', null, aliases)).toBe('FromName');
    expect(resolveCanonicalPilot('SpacedAlias', 99, aliases)).toBe('TrimmedTarget');
    expect(resolveCanonicalPilot('Empty', null, aliases)).toBe('Empty');
    expect(resolveCanonicalPilot('FallbackName', 20, aliases)).toBe('NameAfterEmptyUid');
    expect(resolveCanonicalPilot('Untouched', 30, undefined)).toBe('Untouched');
  });

  it('merges renamed pilots across rounds via name and uid aliases under the canonical name', () => {
    const r1 = makeRace(
      'round-1',
      [
        { overallRank: 1, pilotName: 'OldName', uid: 10, timeTrialRank: 1, finalReached: 0, finalPoints: 20, bestRaceLapMs: null },
        { overallRank: 2, pilotName: 'LegacyTag', uid: null, timeTrialRank: 2, finalReached: 0, finalPoints: 15, bestRaceLapMs: null },
      ],
      1_700_000_000_000_000,
    );
    const r2 = makeRace(
      'round-2',
      [
        { overallRank: 1, pilotName: 'NewName', uid: 20, timeTrialRank: 1, finalReached: 0, finalPoints: 20, bestRaceLapMs: null },
        { overallRank: 2, pilotName: 'RenamedTag', uid: 30, timeTrialRank: 2, finalReached: 0, finalPoints: 15, bestRaceLapMs: null },
      ],
      1_700_001_000_000_000,
    );

    const byUidAlias = computeCupStandings(
      makeCupConfig({
        pointsByOverallRank: [25, 20],
        timeTrialFirstBonus: 0,
        pilotAliases: { 'uid:10': 'NewName', legacytag: 'RenamedTag' },
      }),
      [r1, r2],
    );
    expect(byUidAlias.standings).toHaveLength(2);
    expect(byUidAlias.standings.map((row) => row.pilotName)).toEqual(['NewName', 'RenamedTag']);
    expect(byUidAlias.standings[0]?.racesEntered).toBe(2);
    expect(byUidAlias.standings[0]?.countedPoints).toBe(50);
    expect(byUidAlias.standings[1]?.racesEntered).toBe(2);
    expect(byUidAlias.standings[1]?.countedPoints).toBe(40);

    const byNameAlias = computeCupStandings(
      makeCupConfig({
        pointsByOverallRank: [25, 20],
        timeTrialFirstBonus: 0,
        pilotAliases: { ' oldname ': 'NewName', 'legacytag': 'RenamedTag' },
      }),
      [r1, r2],
    );
    expect(byNameAlias.standings).toHaveLength(2);
    expect(byNameAlias.standings[0]?.pilotName).toBe('NewName');
    expect(byNameAlias.standings[0]?.racesEntered).toBe(2);
  });
});
