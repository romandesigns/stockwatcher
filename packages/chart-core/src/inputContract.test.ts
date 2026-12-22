// Synthetic independent expectations. Former TS math is a reference, not a runtime fallback.
import { expect, test } from "bun:test";
import { createChartRouter } from "./chartRouter.ts";
import { ChartStore } from "./store.ts";
import { buildSlots } from "./scale.ts";
import { bollinger, ema, macd, rsi, vwap } from "./indicatorMath.ts";
import { indicatorDemand, serverIndicatorResults } from "./indicators.ts";
import { parseChartMessage, type Candle, type ChartMessage, type ChartSnapshot } from "./types.ts";
import f from "./fixtures/chart-input-synthetic.json";

const t = f.regularOpenMs;
const candles: Candle[] = f.bars.map(([sec, o, h, l, c, v, n]) => ({ t: t + sec! * 1000, o: o!, h: h!, l: l!, c: c!, v: v!, n: n!, final: true }));
const array = (xs: (number | null)[]) => Float64Array.from(xs.map(x => x ?? NaN));
function line(got: ArrayLike<number>, want: (number | null)[]) {
  expect(got.length).toBe(want.length);
  want.forEach((w, i) => w === null ? expect(Number.isNaN(got[i]!)).toBe(true) : expect(got[i]!).toBeCloseTo(w, 10));
}
function snapshot(timeframe: "15s" | "1m" = "15s"): ChartSnapshot {
  return { type: "chart.snapshot", symbol: "SYNTHETIC", timeframe, session: null, candles: structuredClone(candles), gaps: [], profile: null,
    quality: { duplicates:0,lateExcluded:0,lateApplied:0,outOfOrderReordered:0,correctionsApplied:0,correctionsUnapplied:0,correctionsAmbiguous:0,cancelsApplied:0,cancelsUnapplied:0,cancelsAmbiguous:0,conditionExcluded:0,volumeOnly:0,unrecognizedConditions:0,outsideSession:0,haltsUnmatched:0 } };
}
function decode(m: object): ChartMessage {
  const result = parseChartMessage(JSON.stringify(m));
  expect(result).not.toBeNull(); return result!;
}

test("matched synthetic bars have HLC3 VWAP distinct from two tick VWAPs and the 1m value", () => {
  expect(f.synthetic).toBe(true);
  expect(new Date(t).toISOString()).toBe("2026-10-15T13:30:00.000Z"); // 09:30 ET
  line(vwap(buildSlots(candles, [])), [32 / 3, 230 / 21]);
  const ticks: number[] = [];
  for (const variant of f.variants) {
    const handBars = [0, 15].map(sec => {
      const rows = variant.trades.filter(r => r[0]! >= sec && r[0]! < sec + 15);
      return [rows[0]![1], Math.max(...rows.map(r => r[1]!)), Math.min(...rows.map(r => r[1]!)), rows.at(-1)![1], rows.reduce((n,r) => n + r[2]!,0), rows.length];
    });
    expect(handBars).toEqual(f.bars.map(r => r.slice(1)));
    const pv = variant.trades.reduce((n, r) => n + r[1]! * r[2]!, 0);
    expect(pv).toBe(variant.tickPv);
    ticks.push(pv / 1400);
  }
  line(ticks, [11, 145 / 14]); // independently summed 15400 and 14500; same bars
  expect(Math.abs(ticks[0]! - 230 / 21)).toBeGreaterThan(0.04);
  const coarse: Candle = { ...candles[0]!, h: 13, l: 9, c: 12, v: 1400, n: 8 };
  line(vwap(buildSlots([coarse], [])), [34 / 3]);
});

test("SMA-seeded EMA and classic MACD warm-up match independent fractional answers", () => {
  const x = array(f.emaMacdCloses);
  line(ema(x, 3), [null,null,null,7/3,31/6,127/12]);
  expect(Math.abs(ema(x,3)[3]! - 2.75)).toBeGreaterThan(0.4); // first-price seed control
  const [m,s,h] = macd(x,2,3,2);
  line(m,[null,null,null,5/6,11/9,239/108]);
  line(s,[null,null,null,null,37/36,589/324]);
  line(h,[null,null,null,null,7/36,32/81]);
});

test("RSI skips gaps and carries prior observed close and Wilder seed; gap cause remains external", () => {
  const x = array(f.rsiCloses);
  line(rsi(x,3),[null,null,null,null,75,null,600/11,75]);
  line(rsi(array([10,10,10,10]),3),[null,null,null,50]);
  line(rsi(array([10,11,12,13]),3),[null,null,null,100]);
  line(rsi(array([13,12,11,10]),3),[null,null,null,0]);
  const compact = Float64Array.from(x).filter(Number.isFinite);
  expect([...rsi(x,3)].filter(Number.isFinite)).toEqual([...rsi(compact,3)].filter(Number.isFinite));
  expect(Math.abs(rsi(array(f.rsiCloses.map(v => v ?? 0)),3)[4]! - 75)).toBeGreaterThan(1);
  const outputs = f.coverageControls.map(control => {
    expect(control.missingIndex).toBe(2);
    return [...rsi(x,3)]; // identical observed closes, different known coverage cause
  });
  expect(outputs[0]).toEqual(outputs[1]);
  expect(f.coverageControls.map(c => [c.cause,c.authoritativeCoverage])).toEqual([["no_trades",true],["unavailable",false]]);
  // Neither NaN output nor a finite resumed value certifies feed coverage. No unavailable
  // reason is fabricated as a wire Gap (wire permits no_trades and volume_only_trades only).
});

test("Bollinger population deviation and gap-skipping exclude the sample-SD alternative", () => {
  const [m,u,l] = bollinger(array(f.bbCloses),3,2);
  const w = 2*Math.sqrt(2/3); // deviations [-1,0,1] -> sum squares 2 divided by N=3
  line(m,[null,null,null,2,3]); line(u,[null,null,null,2+w,3+w]); line(l,[null,null,null,2-w,3-w]);
  expect(Math.abs(u[3]! - 4)).toBeGreaterThan(0.3); // sample variance=1 would give upper=4
});

test("chart router uses symbol/timeframe/bin for bars, symbol for tape, and stores RTH separately", () => {
  const r = createChartRouter();
  const stores = new Map<string,ChartStore>(); const seen = new Map<string,string[]>();
  for (const [id,symbol,timeframe,profileBin] of [["a"," synthetic ","15s",0.01],["b","SYNTHETIC","15s",0.05],["c","SYNTHETIC","1m",0.01],["d","OTHER","15s",0.01]] as const) {
    const store = new ChartStore(); stores.set(id,store); seen.set(id,[]);
    r.add(id,{symbol,timeframe,profileBin},m => {
      seen.get(id)!.push(m.type);
      if(m.type==="chart.snapshot")store.applySnapshot(m);
      if(m.type==="chart.update"||m.type==="chart.gap"||m.type==="chart.remove")store.applyIncrement(m);
      if(m.type==="chart.indicators")store.applyIndicators(m);
      if(m.type==="chart.indicator")store.applyIndicatorIncrement(m);
    });
  }
  const dispatch = (m: object) => r.dispatch(decode(m));
  dispatch(snapshot()); // null profile => both 15s bins
  expect([...seen.values()].map(v=>v.length)).toEqual([1,1,0,0]);
  const changed = {...candles[1]!,c:12.5};
  dispatch({type:"chart.update",symbol:"SYNTHETIC",timeframe:"15s",session:"2026-10-15/regular",candle:changed,profileBin:0.01,profile:[]});
  expect(stores.get("a")!.getSeries("SYNTHETIC","15s")!.candles.at(-1)!.c).toBe(12.5);
  expect(stores.get("b")!.getSeries("SYNTHETIC","15s")!.candles.at(-1)!.c).toBe(12);
  for (const rth of [true,false]) dispatch({type:"chart.indicators",symbol:"SYNTHETIC",timeframe:"15s",rth,t:candles.map(c=>c.t),studies:[{key:"vwap",lines:[{name:"VWAP",style:"line",from:0,values:rth?[32/3,230/21]:[20,15]}]}]});
  for(const id of ["a","b"]){
    line(stores.get(id)!.getIndicators("SYNTHETIC","15s",true)!.studies.get("vwap")!.lines[0]!.values,[32/3,230/21]);
    line(stores.get(id)!.getIndicators("SYNTHETIC","15s",false)!.studies.get("vwap")!.lines[0]!.values,[20,15]);
  }
  expect(stores.get("c")!.getIndicators("SYNTHETIC","15s",true)).toBeUndefined();
  const before = structuredClone(stores.get("a")!.getSeries("SYNTHETIC","15s")!.candles);
  dispatch({type:"tape.trade",symbol:"SYNTHETIC",t:t+5000,p:999,s:100,seq:999,exchange:"X",conditions:[],counted:"ohlc_and_volume",reason:null,session:"2026-10-15/regular"});
  expect([...seen.values()].map(v=>v.filter(x=>x==="tape.trade").length)).toEqual([1,1,1,0]);
  expect(stores.get("a")!.getSeries("SYNTHETIC","15s")!.candles).toEqual(before); // no client reaggregation
  dispatch({type:"replay.clock",clock:{mode:"replay",now:t,speed:1,playing:false}});
  expect([...seen.values()].map(v=>v.at(-1))).toEqual(Array(4).fill("replay.clock"));
  r.add("a",{symbol:"OTHER",timeframe:"1m",profileBin:0.01},m=>seen.get("a")!.push(m.type));
  const n=seen.get("a")!.length; dispatch(snapshot()); expect(seen.get("a")!).toHaveLength(n);
  r.remove("b"); const nb=seen.get("b")!.length; dispatch(snapshot());expect(seen.get("b")!).toHaveLength(nb);
});

test("runtime store keeps server warm-up/nulls, no-trade gaps and declared demand without computing", () => {
  const store=new ChartStore();
  const gap={t:t+15000,end:t+30000,reason:"no_trades" as const,v:0,intervals:1};
  store.applySnapshot({...snapshot(),candles:[candles[0]!,{...candles[1]!,t:t+30000},{...candles[0]!,t:t+45000}],gaps:[gap]});
  const series=store.getSeries("SYNTHETIC","15s")!;
  expect(buildSlots(series.candles,series.gaps).map(s=>s.kind)).toEqual(["candle","gap","candle","candle"]);
  expect(series.candles).toHaveLength(3); // gap is not a fourth flat/zero-price candle
  expect(store.getIndicators("SYNTHETIC","15s",true)).toBeUndefined(); // no local fallback
  store.applyIndicators({type:"chart.indicators",symbol:"SYNTHETIC",timeframe:"15s",rth:true,t:[t,t+30000,t+45000],studies:[{key:"ema:3",lines:[{name:"EMA",style:"line",from:1,values:[null,34/3]}]}]});
  line(store.getIndicators("SYNTHETIC","15s",true)!.studies.get("ema:3")!.lines[0]!.values,[null,null,34/3]);
  const rendered=serverIndicatorResults(buildSlots(series.candles,series.gaps),[{id:"e",kind:"ema",period:3}],store.getIndicators("SYNTHETIC","15s",true)!);
  line(rendered[0]!.lines[0]!.values,[null,null,null,34/3]); // joins candle times; gap and warm-up stay empty
  const demand=indicatorDemand([{id:"v",kind:"vwap"}],{extendedHours:false,visibility:{indicators:true}});
  expect(demand.rth).toBe(true);
  expect(indicatorDemand([],{extendedHours:true,visibility:{indicators:true}}).rth).toBe(false);
  // These authored server values seed EMA(3) from three observed closes: (11+12+11)/3.
  // Eligibility needs upstream coverage and retained-seed history, neither encoded by a gap.
});
