//! Associate LLVM's decoded line samples with the original, versioned calls.
use crate::Result;
use scoop_profile::{
    BodyId, BodyKey, Counter, InlineOrigin, Location, SampleCall, SampleFunction, SampleIndex,
    SampleKind, SampleWeight,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
pub(super) struct Symbols {
    symbols: Vec<Symbol>,
    sample_functions: Vec<SampleFunction>,
}

#[derive(Deserialize)]
struct Symbol {
    symbol: String,
    body: BodyId,
}

#[derive(Default)]
pub(super) struct Maps {
    symbols: BTreeMap<String, BodyId>,
    bodies: BTreeMap<BodyId, Option<SampleFunction>>,
}

impl Maps {
    pub fn include(&mut self, source: Symbols) {
        self.symbols
            .extend(source.symbols.into_iter().map(|s| (s.symbol, s.body)));
        for mut function in source.sample_functions {
            function
                .calls
                .sort_by_key(|call| (call.offset, call.position));
            self.bodies
                .entry(function.key.body)
                .and_modify(|previous| {
                    if previous.as_ref() != Some(&function) {
                        *previous = None;
                    }
                })
                .or_insert(Some(function));
        }
    }
    fn body(&self, id: BodyId) -> Option<&SampleFunction> {
        self.bodies.get(&id)?.as_ref()
    }
    fn named(&self, target: Option<BodyId>, name: &str) -> bool {
        target.is_some_and(|id| {
            self.symbols.get(name) == Some(&id)
                || self.body(id).is_some_and(|body| body.name == name)
        })
    }
}

#[derive(Deserialize)]
pub(super) struct Function {
    name: String,
    total: u64,
    #[serde(default)]
    body: Vec<Line>,
    #[serde(default)]
    callsites: Vec<InlineSite>,
}

#[derive(Deserialize)]
struct Line {
    line: u32,
    samples: u64,
    #[serde(default)]
    calls: Vec<Called>,
}
#[derive(Deserialize)]
struct Called {
    function: String,
    samples: u64,
}
#[derive(Deserialize)]
struct InlineSite {
    line: u32,
    samples: Vec<Function>,
}

#[derive(Default)]
struct Totals {
    functions: BTreeMap<BodyKey, SampleWeight>,
    sites: BTreeMap<Counter, SampleWeight>,
    unmapped: u64,
    ambiguous: u64,
}

fn add(total: &mut u64, weight: u64) -> Result<()> {
    *total = total
        .checked_add(weight)
        .ok_or("CPU sample weight overflow")?;
    Ok(())
}

impl Totals {
    fn site<'a>(
        &mut self,
        maps: &Maps,
        body: &'a SampleFunction,
        path: &[InlineOrigin],
        line: u32,
        callee: Option<&str>,
        weight: u64,
    ) -> Result<Option<(Counter, &'a SampleCall)>> {
        let mut candidates = body
            .calls
            .iter()
            .filter(|c| c.offset == line && callee.is_none_or(|name| maps.named(c.target, name)));
        let Some(call) = candidates.next() else {
            if callee.is_some() {
                add(&mut self.unmapped, weight)?;
            }
            return Ok(None);
        };
        if candidates.next().is_some() {
            add(&mut self.ambiguous, weight)?;
            return Ok(None);
        }
        let site = Counter {
            location: Location {
                body: body.key,
                position: call.position,
            },
            inlined_at: path.to_vec(),
        };
        add(&mut self.sites.entry(site.clone()).or_default().0, weight)?;
        Ok(Some((site, call)))
    }

    fn record(
        &mut self,
        maps: &Maps,
        sample: &Function,
        body: &SampleFunction,
        path: &mut Vec<InlineOrigin>,
    ) -> Result<()> {
        let inlined: BTreeSet<_> = sample.callsites.iter().map(|s| s.line).collect();
        for row in &sample.body {
            add(
                &mut self.functions.entry(body.key).or_default().0,
                row.samples,
            )?;
            if inlined.contains(&row.line) {
                continue;
            }
            if row.calls.is_empty() {
                self.site(maps, body, path, row.line, None, row.samples)?;
            } else {
                for call in &row.calls {
                    self.site(
                        maps,
                        body,
                        path,
                        row.line,
                        Some(&call.function),
                        call.samples,
                    )?;
                }
            }
        }
        for inline in &sample.callsites {
            for child in &inline.samples {
                if let Some((site, call)) = self.site(
                    maps,
                    body,
                    path,
                    inline.line,
                    Some(&child.name),
                    child.total,
                )? {
                    let Some(target) = call.target.and_then(|id| maps.body(id)) else {
                        // The parent call is known even when a prebuilt child's body is absent.
                        add(&mut self.unmapped, child.total)?;
                        continue;
                    };
                    path.push(InlineOrigin::Call(site.location));
                    self.record(maps, child, target, path)?;
                    path.pop();
                }
            }
        }
        Ok(())
    }
}

pub(super) fn index(maps: Maps, profile: Vec<Function>, build_id: String) -> Result<SampleIndex> {
    let mut total = Totals::default();
    for f in &profile {
        if let Some(body) = maps.symbols.get(&f.name).and_then(|id| maps.body(*id)) {
            total.record(&maps, f, body, &mut Vec::new())?;
        } else {
            add(&mut total.unmapped, f.total)?;
        }
    }
    Ok(SampleIndex {
        schema: 1,
        kind: SampleKind::CpuSamples,
        target: super::TARGET.into(),
        build_id,
        functions: total.functions.into_iter().collect(),
        sites: total.sites.into_iter().collect(),
        unmapped_weight: total.unmapped,
        ambiguous_weight: total.ambiguous,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn physical_symbols_and_inline_targets_recover_only_unambiguous_calls() {
        let key = |byte: u8| json!({"body":format!("{byte:02x}").repeat(32),"fingerprint":"aa".repeat(32)});
        let caller = key(1);
        let inner = key(2);
        let leaf = key(3);
        let mut maps = Maps::default();
        maps.include(serde_json::from_value(json!({
            "symbols":[{"symbol":"S_caller","body":caller["body"]},{"symbol":"S_inner","body":inner["body"]},{"symbol":"S_leaf","body":leaf["body"]}],
            "sample_functions":[
                {"key":caller,"name":"caller","line":10,"calls":[
                    {"offset":2,"position":3,"target":inner["body"]},{"offset":4,"position":8,"target":leaf["body"]},
                    {"offset":4,"position":9,"target":leaf["body"]},{"offset":5,"position":10,"target":leaf["body"]}]},
                {"key":inner,"name":"inner","line":30,"calls":[{"offset":1,"position":2,"target":leaf["body"]}]}
            ]})).unwrap());
        let raw = serde_json::from_value(json!([
            {"name":"S_caller","total":80,"body":[{"line":4,"samples":9}],
             "callsites":[{"line":2,"samples":[{"name":"inner","total":60,
                "body":[{"line":1,"samples":57,"calls":[{"function":"S_leaf","samples":50}]}]}]},
                {"line":5,"samples":[{"name":"S_leaf","total":3}]}]},
            {"name":"caller","total":7}
        ]))
        .unwrap();
        let result = index(maps, raw, "aabb".into()).unwrap();
        assert_eq!(result.unmapped_weight, 10);
        assert_eq!(result.ambiguous_weight, 9);
        assert_eq!(result.sites.len(), 3);
        let (outer, inner) = (&result.sites[0], &result.sites[2]);
        assert_eq!(outer.1, SampleWeight(60));
        assert_eq!(inner.1, SampleWeight(50));
        assert_eq!(
            inner.0.inlined_at,
            vec![InlineOrigin::Call(outer.0.location)]
        );
    }
}
