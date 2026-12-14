//! The engines and the 41 loads of the benchmark (decisions K1, K5, K6 and K11 and the workload table of the PRD; the
//! table loads W23–W29 come from E21 and *Cargas del banco* of tables-schema.prd.md, W30–W32 from IX15 and *Cargas
//! del banco* of tables-indexes.prd.md, the query loads W33–W35 from CU22 of queries-single-table.prd.md, the JSON
//! path loads W36 and W37 from TJ20 of queries-text-json.prd.md, the nearest neighbour loads W38 and W39 from VQ16
//! of queries-vectors.prd.md, and the cosine nearest neighbour loads W40 and W41 from NV7 of
//! tables-vector-kernels.prd.md).

/// The six engines, in the order of K3: the order of the runs, of the report's columns and of the options list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Engine {
    Krummi,
    Voron,
    Lmdb,
    Redb,
    Canopydb,
    Fjall,
}

impl Engine {
    pub const ALL: [Engine; 6] = [
        Engine::Krummi,
        Engine::Voron,
        Engine::Lmdb,
        Engine::Redb,
        Engine::Canopydb,
        Engine::Fjall,
    ];

    /// The engines of a `--solo-krummi-voron` run, in the order of K3 (B2 of the Krummi and Voron only PRD).
    pub const KRUMMI_VORON: [Engine; 2] = [Engine::Krummi, Engine::Voron];

    /// The engines a run measures, in the order of K3.
    pub fn measured(only_krummi_voron: bool) -> &'static [Engine] {
        if only_krummi_voron {
            &Engine::KRUMMI_VORON
        } else {
            &Engine::ALL
        }
    }

    /// The name the report and the messages use.
    pub fn name(self) -> &'static str {
        match self {
            Engine::Krummi => "Krummi",
            Engine::Voron => "Voron",
            Engine::Lmdb => "LMDB",
            Engine::Redb => "redb",
            Engine::Canopydb => "canopydb",
            Engine::Fjall => "fjall",
        }
    }

    /// The identifier of the worker protocol.
    pub fn id(self) -> &'static str {
        match self {
            Engine::Krummi => "krummi",
            Engine::Voron => "voron",
            Engine::Lmdb => "lmdb",
            Engine::Redb => "redb",
            Engine::Canopydb => "canopydb",
            Engine::Fjall => "fjall",
        }
    }

    pub fn from_id(id: &str) -> Option<Engine> {
        Engine::ALL.into_iter().find(|e| e.id() == id)
    }

    /// The options the benchmark changes in this engine (K3, *Opciones cambiadas*), each without a final period.
    /// The workers apply exactly these and nothing else.
    pub fn changed_options(self) -> &'static [&'static str] {
        match self {
            Engine::Krummi | Engine::Voron | Engine::Redb => &[],
            Engine::Lmdb => &[
                "tamaño del mapa de 1 GiB",
                "claves duplicadas ordenadas en W19 y W20",
                "claves enteras en W21 y W22",
            ],
            Engine::Canopydb => &["confirmación que espera al disco del diario"],
            Engine::Fjall => &[
                "caché de bloques de 1 GiB",
                "llevar el diario al disco (SyncData) en cada confirmación",
            ],
        }
    }
}

/// The 41 loads, in the order of the workload table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Load {
    W1,
    W2,
    W3,
    W4,
    W5,
    W6,
    W7,
    W8,
    W9,
    W10,
    W11,
    W12,
    W13,
    W14,
    W15,
    W16,
    W17,
    W18,
    W19,
    W20,
    W21,
    W22,
    W23,
    W24,
    W25,
    W26,
    W27,
    W28,
    W29,
    W30,
    W31,
    W32,
    W33,
    W34,
    W35,
    W36,
    W37,
    W38,
    W39,
    W40,
    W41,
}

/// A measurement the process of a JSON path load W36 or W37 takes besides the load itself, in the same repetitions and
/// with the same rows (TJ20): its direct operation, the reference of its threshold, and the floor, a scan of the same
/// rows reading the same text from a `string` column, shown without threshold. A nearest neighbour load W38–W41
/// takes only its direct operation, the 7.6 search (VQ16, NV7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Direct,
    Floor,
}

impl Side {
    pub const ALL: [Side; 2] = [Side::Direct, Side::Floor];

    /// The identifier of the worker protocol.
    pub fn id(self) -> &'static str {
        match self {
            Side::Direct => "direct",
            Side::Floor => "floor",
        }
    }

    pub fn from_id(id: &str) -> Option<Side> {
        Side::ALL.into_iter().find(|s| s.id() == id)
    }
}

/// Where the store of a load starts (column *Empieza en*).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// A new, empty store.
    Empty,
    /// A fresh copy of the base store (K4).
    Base,
    /// A copy of the store left by the last measured repetition of another load.
    After(Load),
}

impl Load {
    pub const ALL: [Load; 41] = [
        Load::W1,
        Load::W2,
        Load::W3,
        Load::W4,
        Load::W5,
        Load::W6,
        Load::W7,
        Load::W8,
        Load::W9,
        Load::W10,
        Load::W11,
        Load::W12,
        Load::W13,
        Load::W14,
        Load::W15,
        Load::W16,
        Load::W17,
        Load::W18,
        Load::W19,
        Load::W20,
        Load::W21,
        Load::W22,
        Load::W23,
        Load::W24,
        Load::W25,
        Load::W26,
        Load::W27,
        Load::W28,
        Load::W29,
        Load::W30,
        Load::W31,
        Load::W32,
        Load::W33,
        Load::W34,
        Load::W35,
        Load::W36,
        Load::W37,
        Load::W38,
        Load::W39,
        Load::W40,
        Load::W41,
    ];

    /// The loads of K9, whose store size the report gives (W23, W24, W25 and W29 by E21; W30 by IX15).
    pub const SIZED: [Load; 13] = [
        Load::W1,
        Load::W2,
        Load::W3,
        Load::W14,
        Load::W15,
        Load::W17,
        Load::W19,
        Load::W21,
        Load::W23,
        Load::W24,
        Load::W25,
        Load::W29,
        Load::W30,
    ];

    /// The number of the load: `1` for W1.
    pub fn number(self) -> u64 {
        self as u64 + 1
    }

    /// The identifier of the worker protocol: `W1`.
    pub fn id(self) -> String {
        format!("W{}", self.number())
    }

    pub fn from_id(id: &str) -> Option<Load> {
        Load::ALL.into_iter().find(|l| l.id() == id)
    }

    /// The name the report uses.
    pub fn name(self) -> &'static str {
        match self {
            Load::W1 => "carga-en-orden",
            Load::W2 => "carga-al-azar",
            Load::W3 => "carga-masiva",
            Load::W4 => "escrituras-sueltas",
            Load::W5 => "escrituras-concurrentes-4",
            Load::W6 => "escrituras-concurrentes-16",
            Load::W7 => "lecturas-al-azar",
            Load::W8 => "lecturas-al-azar-4",
            Load::W9 => "lecturas-al-azar-16",
            Load::W10 => "recorrido",
            Load::W11 => "intervalos",
            Load::W12 => "lecturas-con-escritor",
            Load::W13 => "escritor-con-lectores",
            Load::W14 => "borrado",
            Load::W15 => "reutilizacion",
            Load::W16 => "apertura",
            Load::W17 => "valores-grandes-carga",
            Load::W18 => "valores-grandes-lectura",
            Load::W19 => "multivalor-carga",
            Load::W20 => "multivalor-lectura",
            Load::W21 => "tamano-fijo-carga",
            Load::W22 => "tamano-fijo-lectura",
            Load::W23 => "tabla-insercion-en-orden",
            Load::W24 => "tabla-insercion-al-azar",
            Load::W25 => "tabla-carga-masiva",
            Load::W26 => "tabla-lecturas",
            Load::W27 => "tabla-intervalos",
            Load::W28 => "tabla-actualizacion",
            Load::W29 => "tabla-borrado",
            Load::W30 => "tabla-insercion-con-indices",
            Load::W31 => "tabla-busqueda-por-indice",
            Load::W32 => "tabla-intervalos-de-indice",
            Load::W33 => "consulta-lecturas",
            Load::W34 => "consulta-intervalos",
            Load::W35 => "consulta-intervalos-de-indice",
            Load::W36 => "consulta-ruta-json-temprana",
            Load::W37 => "consulta-ruta-json-tardia",
            Load::W38 => "consulta-vecinos-exactos",
            Load::W39 => "consulta-vecinos-aproximados",
            Load::W40 => "consulta-vecinos-coseno-exactos",
            Load::W41 => "consulta-vecinos-coseno-aproximados",
        }
    }

    pub fn start(self) -> Start {
        match self {
            Load::W1
            | Load::W2
            | Load::W3
            | Load::W17
            | Load::W19
            | Load::W21
            | Load::W23
            | Load::W24
            | Load::W25
            | Load::W30
            | Load::W36
            | Load::W37
            | Load::W38
            | Load::W39
            | Load::W40
            | Load::W41 => Start::Empty,
            Load::W18 => Start::After(Load::W17),
            Load::W20 => Start::After(Load::W19),
            Load::W22 => Start::After(Load::W21),
            // Each in its own copy of W23's store (K4 as annotated on 2026-11-10).
            Load::W26 | Load::W27 | Load::W28 | Load::W29 => Start::After(Load::W23),
            // Each in its own copy of W30's store (K4 as annotated on 2026-11-18).
            Load::W31 | Load::W32 => Start::After(Load::W30),
            // A query load in its own copy of the store of its reference (K4 as annotated on 2026-11-28).
            Load::W33 | Load::W34 => Start::After(Load::W23),
            Load::W35 => Start::After(Load::W30),
            _ => Start::Base,
        }
    }

    /// The loads that only read (K4): their process opens the store once and measures with warm caches.
    pub fn read_only(self) -> bool {
        matches!(
            self,
            Load::W7
                | Load::W8
                | Load::W9
                | Load::W10
                | Load::W11
                | Load::W18
                | Load::W20
                | Load::W22
                | Load::W26
                | Load::W27
                | Load::W31
                | Load::W32
                | Load::W33
                | Load::W34
                | Load::W35
                | Load::W36
                | Load::W37
                | Load::W38
                | Load::W39
                | Load::W40
                | Load::W41
        )
    }

    /// The loads of structures that only some engines offer natively (K6).
    pub fn native_only(self) -> bool {
        matches!(self, Load::W19 | Load::W20 | Load::W21 | Load::W22)
    }

    /// The table loads W23–W41 (E21, IX15, CU22, TJ20, VQ16, NV7): their Krummi side runs on Krummi's table API.
    pub fn is_table(self) -> bool {
        matches!(
            self,
            Load::W23
                | Load::W24
                | Load::W25
                | Load::W26
                | Load::W27
                | Load::W28
                | Load::W29
                | Load::W30
                | Load::W31
                | Load::W32
                | Load::W33
                | Load::W34
                | Load::W35
                | Load::W36
                | Load::W37
                | Load::W38
                | Load::W39
                | Load::W40
                | Load::W41
        )
    }

    /// The direct table operation a query load W33–W35 does with a prepared statement, on its store and with its
    /// data and quantities (CU22): W26, W27 and W32. `None` for the other loads.
    pub fn reference(self) -> Option<Load> {
        match self {
            Load::W33 => Some(Load::W26),
            Load::W34 => Some(Load::W27),
            Load::W35 => Some(Load::W32),
            _ => None,
        }
    }

    /// The query loads W33–W41 (CU22, TJ20, VQ16, NV7): only Krummi runs them.
    pub fn is_query(self) -> bool {
        self.reference().is_some() || self.is_json_path() || self.is_nearest()
    }

    /// The JSON path loads W36 and W37 (TJ20): their direct operation is no load of the benchmark, so their process
    /// measures it beside them, with the floor ([`Load::sides`]).
    pub fn is_json_path(self) -> bool {
        matches!(self, Load::W36 | Load::W37)
    }

    /// The nearest neighbour loads W38 and W39 (VQ16) and their cosine twins W40 and W41 (NV7): their direct
    /// operation, the 7.6 search, is no load of the benchmark either, so their process measures it beside them
    /// ([`Load::sides`]).
    pub fn is_nearest(self) -> bool {
        matches!(self, Load::W38 | Load::W39 | Load::W40 | Load::W41)
    }

    /// What the process of this load measures besides it: the direct operation and the floor of a JSON path load
    /// (TJ20), the direct operation of a nearest neighbour load (VQ16); nothing for the others.
    pub fn sides(self) -> &'static [Side] {
        if self.is_json_path() {
            &Side::ALL
        } else if self.is_nearest() {
            &[Side::Direct]
        } else {
            &[]
        }
    }

    /// The measurement Krummi's metric in this load is compared with for its threshold (K7): Voron's in the same load,
    /// or, in a query load W33–W35, Krummi's in its reference (CU22). A JSON path or nearest neighbour load is compared
    /// with its direct operation instead ([`Side::Direct`], TJ20, VQ16).
    pub fn threshold_reference(self) -> (Load, Engine) {
        match self.reference() {
            Some(reference) => (reference, Engine::Krummi),
            None => (self, Engine::Voron),
        }
    }

    /// The load whose worker process measures this one: W13 is measured in W12's (K3), W37 in W36's, which builds the
    /// table both scan (TJ20), W39 in W38's, which builds the table and the vector index both search (VQ16), and W41
    /// in W40's likewise (NV7); every other load in its own.
    pub fn process(self) -> Load {
        match self {
            Load::W13 => Load::W12,
            Load::W37 => Load::W36,
            Load::W39 => Load::W38,
            Load::W41 => Load::W40,
            load => load,
        }
    }

    /// The loads the process of this load measures and prints, in table order: itself and those of [`Load::process`].
    pub fn printed(self) -> &'static [Load] {
        match self {
            Load::W12 => &[Load::W12, Load::W13],
            Load::W36 => &[Load::W36, Load::W37],
            Load::W38 => &[Load::W38, Load::W39],
            Load::W40 => &[Load::W40, Load::W41],
            Load::W13 | Load::W37 | Load::W39 | Load::W41 => &[],
            load => {
                // `Load::ALL` lists the loads in declaration order, so a load's discriminant is its position.
                static LOADS: [Load; Load::ALL.len()] = Load::ALL;
                std::slice::from_ref(&LOADS[load as usize])
            }
        }
    }

    /// Whether a worker process runs this load: not W13, W37, W39 nor W41 ([`Load::process`]).
    pub fn has_process(self) -> bool {
        self.process() == self
    }
}

/// Whether `engine` runs `load` (K6): canopydb and fjall have no multi-value trees or integer keys, the table loads
/// compare Krummi only with Voron's tables (E21), and only Krummi has queries (CU22).
pub fn runs(engine: Engine, load: Load) -> bool {
    if load.is_query() {
        return engine == Engine::Krummi;
    }
    if load.is_table() {
        return matches!(engine, Engine::Krummi | Engine::Voron);
    }
    !(load.native_only() && matches!(engine, Engine::Canopydb | Engine::Fjall))
}

/// The stores nothing needs once `loads[i]` has run, `loads` being an engine's loads in the order it runs them: the
/// load's own store unless a later load starts from it, then the store it started from (K4) unless a later load starts
/// from that one too. So W23's store stays until the last of W26–W29, and W30's until the last of W31 and W32.
pub fn released(loads: &[Load], i: usize) -> Vec<Load> {
    let needed = |store: Load| {
        loads[i + 1..]
            .iter()
            .any(|l| l.start() == Start::After(store))
    };
    let load = loads[i];
    let mut released = Vec::new();
    if !needed(load) {
        released.push(load);
    }
    if let Start::After(previous) = load.start()
        && !needed(previous)
    {
        released.push(previous);
    }
    released
}

/// A complete run or the reduced one (K11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    Full,
    Reduced,
}

impl Scale {
    pub fn id(self) -> &'static str {
        match self {
            Scale::Full => "full",
            Scale::Reduced => "reduced",
        }
    }

    pub fn from_id(id: &str) -> Option<Scale> {
        match id {
            "full" => Some(Scale::Full),
            "reduced" => Some(Scale::Reduced),
            _ => None,
        }
    }

    /// Repetitions without measuring (the warm-up) and measured ones (K8, K11).
    pub fn repetitions(self) -> (u32, u32) {
        match self {
            Scale::Full => (1, 3),
            Scale::Reduced => (0, 1),
        }
    }

    /// Entries of the base store (K4).
    pub fn base_entries(self) -> u64 {
        match self {
            Scale::Full => 1_000_000,
            Scale::Reduced => 10_000,
        }
    }
}

/// Bytes of every key (K4).
pub const KEY_LEN: usize = 16;
/// Bytes of every value unless a load says otherwise (K4).
pub const VALUE_LEN: usize = 100;
/// Entries per write of the batched loads.
pub const BATCH: u64 = 1_000;

/// The rows of the table of the nearest neighbour loads W38–W41 (VQ16, NV7), and in the reduced run, where W39's and
/// W41's searches take the exact path because no more than VI6's threshold of 20,000 rows pass.
pub const NEAREST_ROWS: u64 = 100_000;
pub const NEAREST_ROWS_REDUCED: u64 = 10_000;
/// The searches of a repetition of W38–W41: enough for a repetition of W38, whose statement and direct operation
/// compute 10,000 distances in each, to last long enough to time, and a tenth in the reduced run.
pub const NEAREST_SEARCHES: u64 = 1_000;
pub const NEAREST_SEARCHES_REDUCED: u64 = 100;

/// The quantities of a load at a scale (columns *Qué hace* and *Reducida*). Fields a load does not use are 0, except
/// `threads` (1) and `value_len` (100).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Params {
    /// Entries the load writes, removes or reads once each (per thread for W8 and W9).
    pub entries: u64,
    /// Entries per write.
    pub batch: u64,
    /// Threads that write (W5, W6) or read (W8, W9, W12).
    pub threads: u64,
    /// Bytes of every value the load writes.
    pub value_len: usize,
    /// Scans of W11, W27 and W32, and their length.
    pub ranges: u64,
    pub range_len: u64,
    /// W12: writes of the writer and reads per read transaction of each reader.
    pub writes: u64,
    pub reads_per_transaction: u64,
    /// W16: opens.
    pub opens: u64,
    /// W38–W41: searches per repetition, each of the 10 nearest neighbours of its own query vector.
    pub searches: u64,
    /// W19, W20: keys and values per key.
    pub keys: u64,
    pub values_per_key: u64,
}

const NONE: Params = Params {
    entries: 0,
    batch: 0,
    threads: 1,
    value_len: VALUE_LEN,
    ranges: 0,
    range_len: 0,
    writes: 0,
    reads_per_transaction: 0,
    opens: 0,
    searches: 0,
    keys: 0,
    values_per_key: 0,
};

/// The quantities of `load` at `scale`.
pub fn params(load: Load, scale: Scale) -> Params {
    let full = scale == Scale::Full;
    let pick = |f: u64, r: u64| if full { f } else { r };
    let n = scale.base_entries();
    match load {
        Load::W1 | Load::W2 | Load::W14 | Load::W15 => Params {
            entries: n,
            batch: BATCH,
            ..NONE
        },
        Load::W3 => Params {
            entries: n,
            batch: n,
            ..NONE
        },
        Load::W4 | Load::W5 | Load::W6 => Params {
            entries: pick(10_000, 160),
            batch: 1,
            threads: match load {
                Load::W4 => 1,
                Load::W5 => 4,
                _ => 16,
            },
            ..NONE
        },
        Load::W7 | Load::W8 | Load::W9 | Load::W10 => Params {
            entries: n,
            threads: match load {
                Load::W8 => 4,
                Load::W9 => 16,
                _ => 1,
            },
            ..NONE
        },
        Load::W11 => Params {
            ranges: pick(100_000, 1_000),
            range_len: 100,
            ..NONE
        },
        Load::W12 | Load::W13 => Params {
            threads: 4,
            writes: pick(1_000, 10),
            batch: 100,
            reads_per_transaction: 1_000,
            ..NONE
        },
        Load::W16 => Params {
            opens: pick(100, 10),
            ..NONE
        },
        Load::W17 | Load::W18 => Params {
            entries: pick(4_096, 64),
            batch: 256,
            value_len: 64 * 1024,
            ..NONE
        },
        Load::W19 | Load::W20 => Params {
            keys: pick(100_000, 1_000),
            values_per_key: 10,
            batch: BATCH,
            value_len: 16,
            ..NONE
        },
        Load::W21 | Load::W22 => Params {
            entries: n,
            batch: BATCH,
            value_len: 8,
            ..NONE
        },
        // The table loads (E21, IX15): `entries` rows, in writes of 1,000 (W25: one load with every row); W26 reads
        // them and W27 scans them; W31 looks up every row of W30's table in an index and W32 scans that index.
        Load::W23 | Load::W24 | Load::W28 | Load::W29 | Load::W30 => Params {
            entries: n,
            batch: BATCH,
            ..NONE
        },
        Load::W25 => Params {
            entries: n,
            batch: n,
            ..NONE
        },
        Load::W26 | Load::W31 => Params { entries: n, ..NONE },
        Load::W27 | Load::W32 => Params {
            entries: n,
            ranges: pick(100_000, 1_000),
            range_len: 100,
            ..NONE
        },
        // A query load has the quantities of its reference (K11 as annotated on 2026-11-28).
        Load::W33 | Load::W34 | Load::W35 => params(load.reference().expect("a query load"), scale),
        // The JSON path loads scan every row of their table once per repetition (TJ20).
        Load::W36 | Load::W37 => Params { entries: n, ..NONE },
        // The nearest neighbour loads search a table of 100,000 rows, 10,000 in the reduced run (VQ16, NV7).
        Load::W38 | Load::W39 | Load::W40 | Load::W41 => Params {
            entries: pick(NEAREST_ROWS, NEAREST_ROWS_REDUCED),
            searches: pick(NEAREST_SEARCHES, NEAREST_SEARCHES_REDUCED),
            ..NONE
        },
    }
}

/// The operations a repetition of `load` counts (column *Operaciones*), or `None` when they depend on the run (W11,
/// W27, W32, W34 and W35 count the entries read, W12 the reads finished while the writer runs); a query load counts
/// as its reference, and a nearest neighbour load its searches. The orchestrator checks every worker's count against
/// it (AC-K5).
pub fn expected_operations(load: Load, scale: Scale) -> Option<u64> {
    if let Some(reference) = load.reference() {
        return expected_operations(reference, scale);
    }
    let p = params(load, scale);
    match load {
        Load::W11 | Load::W12 | Load::W27 | Load::W32 => None,
        Load::W8 | Load::W9 => Some(p.entries * p.threads),
        Load::W13 => Some(p.writes * p.batch),
        Load::W16 => Some(p.opens),
        Load::W19 | Load::W20 => Some(p.keys * p.values_per_key),
        Load::W38 | Load::W39 | Load::W40 | Load::W41 => Some(p.searches),
        _ => Some(p.entries),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table_data;
    use krummi::table::EXACT_THRESHOLD;

    #[test]
    fn names_and_ids_follow_the_workload_table() {
        assert_eq!(Load::ALL.len(), 41);
        assert_eq!(Load::W1.id(), "W1");
        assert_eq!(Load::W22.id(), "W22");
        assert_eq!(Load::from_id("W13"), Some(Load::W13));
        assert_eq!(Load::W13.name(), "escritor-con-lectores");
        assert_eq!(Load::W21.name(), "tamano-fijo-carga");
        assert_eq!(Engine::from_id("canopydb"), Some(Engine::Canopydb));
        let names: Vec<_> = Engine::ALL.iter().map(|e| e.name()).collect();
        assert_eq!(
            names,
            ["Krummi", "Voron", "LMDB", "redb", "canopydb", "fjall"]
        );
    }

    #[test]
    fn only_canopydb_and_fjall_skip_the_native_loads() {
        for load in Load::ALL {
            for engine in Engine::ALL {
                if load.is_table() {
                    continue;
                }
                let skipped = !runs(engine, load);
                let expected =
                    load.native_only() && matches!(engine, Engine::Canopydb | Engine::Fjall);
                assert_eq!(skipped, expected, "{engine:?} {load:?}");
            }
        }
        let natives: Vec<_> = Load::ALL.into_iter().filter(|l| l.native_only()).collect();
        assert_eq!(natives, [Load::W19, Load::W20, Load::W21, Load::W22]);
    }

    #[test]
    fn full_operations_are_those_of_the_table() {
        let ops: Vec<_> = Load::ALL
            .iter()
            .map(|&l| expected_operations(l, Scale::Full))
            .collect();
        let m = Some(1_000_000);
        assert_eq!(
            ops,
            [
                m,
                m,
                m,
                Some(10_000),
                Some(10_000),
                Some(10_000),
                m,
                Some(4_000_000),
                Some(16_000_000),
                m,
                None,
                None,
                Some(100_000),
                m,
                m,
                Some(100),
                Some(4_096),
                Some(4_096),
                m,
                m,
                m,
                m,
                m,
                m,
                m,
                m,
                None,
                m,
                m,
                m,
                m,
                None,
                m,
                None,
                None,
                m,
                m,
                Some(1_000),
                Some(1_000),
                Some(1_000),
                Some(1_000)
            ]
        );
    }

    #[test]
    fn reduced_quantities_are_those_of_the_reducida_column() {
        let r = |l| params(l, Scale::Reduced);
        let ops = |l| expected_operations(l, Scale::Reduced);
        assert_eq!(Scale::Reduced.base_entries(), 10_000);
        for l in [
            Load::W1,
            Load::W2,
            Load::W3,
            Load::W7,
            Load::W10,
            Load::W14,
            Load::W21,
            Load::W22,
        ] {
            assert_eq!(ops(l), Some(10_000), "{l:?}");
        }
        assert_eq!((r(Load::W4).entries, r(Load::W4).threads), (160, 1));
        assert_eq!((r(Load::W5).entries / r(Load::W5).threads), 40);
        assert_eq!((r(Load::W6).entries / r(Load::W6).threads), 10);
        assert_eq!(ops(Load::W8), Some(40_000));
        assert_eq!(ops(Load::W9), Some(160_000));
        assert_eq!(r(Load::W11).ranges, 1_000);
        assert_eq!((r(Load::W12).writes, r(Load::W12).batch), (10, 100));
        assert_eq!(ops(Load::W13), Some(1_000));
        assert_eq!(ops(Load::W16), Some(10));
        assert_eq!(ops(Load::W17), Some(64));
        assert_eq!(ops(Load::W18), Some(64));
        assert_eq!((r(Load::W19).keys, ops(Load::W19)), (1_000, Some(10_000)));
        // Sizes of keys, values and writes and thread counts do not change (K11).
        for l in Load::ALL {
            let (f, red) = (params(l, Scale::Full), r(l));
            assert_eq!(
                (f.threads, f.value_len, f.range_len),
                (red.threads, red.value_len, red.range_len)
            );
            if !matches!(l, Load::W3 | Load::W25) {
                assert_eq!(f.batch, red.batch, "{l:?}");
            }
        }
        assert_eq!(Scale::Reduced.repetitions(), (0, 1));
        assert_eq!(Scale::Full.repetitions(), (1, 3));
    }

    // E21 and *Cargas del banco* of tables-schema.prd.md; K4, K6, K7, K9 and K11 of the benchmark PRD as annotated on
    // 2026-11-10.
    #[test]
    fn table_loads_follow_the_tables_prd() {
        let tables = [
            Load::W23,
            Load::W24,
            Load::W25,
            Load::W26,
            Load::W27,
            Load::W28,
            Load::W29,
        ];
        assert_eq!(Load::ALL[22..29], tables);
        let ids: Vec<_> = tables.iter().map(|l| l.id()).collect();
        assert_eq!(ids, ["W23", "W24", "W25", "W26", "W27", "W28", "W29"]);
        assert_eq!(Load::from_id("W29"), Some(Load::W29));
        let names: Vec<_> = tables.iter().map(|l| l.name()).collect();
        assert_eq!(
            names,
            [
                "tabla-insercion-en-orden",
                "tabla-insercion-al-azar",
                "tabla-carga-masiva",
                "tabla-lecturas",
                "tabla-intervalos",
                "tabla-actualizacion",
                "tabla-borrado",
            ]
        );
        assert_eq!(table_data::W23, Load::W23.number());
        assert_eq!(table_data::W29, Load::W29.number());
        let starts: Vec<_> = tables.iter().map(|l| l.start()).collect();
        let after = Start::After(Load::W23);
        assert_eq!(
            starts,
            [
                Start::Empty,
                Start::Empty,
                Start::Empty,
                after,
                after,
                after,
                after
            ]
        );
        let read_only: Vec<_> = tables.iter().filter(|l| l.read_only()).collect();
        assert_eq!(read_only, [&Load::W26, &Load::W27]);
        assert!(tables.iter().all(|l| l.has_process() && !l.native_only()));
        // Only Krummi and Voron run them; the other engines say `no aplica` (E21, K6).
        for load in tables {
            for engine in Engine::ALL {
                assert_eq!(
                    runs(engine, load),
                    matches!(engine, Engine::Krummi | Engine::Voron),
                    "{engine:?} {load:?}"
                );
            }
        }
        // K9: the sizes after W23, W24, W25 and W29, after the 8 of the tree loads.
        assert_eq!(
            Load::SIZED[8..12],
            [Load::W23, Load::W24, Load::W25, Load::W29]
        );
    }

    // IX15 and *Cargas del banco* of tables-indexes.prd.md; K4, K7, K9 and K11 of the benchmark PRD as annotated on
    // 2026-11-18.
    #[test]
    fn index_loads_follow_the_indexes_prd() {
        let indexes = [Load::W30, Load::W31, Load::W32];
        assert_eq!(Load::ALL[29..32], indexes);
        let ids: Vec<_> = indexes.iter().map(|l| l.id()).collect();
        assert_eq!(ids, ["W30", "W31", "W32"]);
        assert_eq!(Load::from_id("W32"), Some(Load::W32));
        assert_eq!(Load::from_id("W42"), None);
        let names: Vec<_> = indexes.iter().map(|l| l.name()).collect();
        assert_eq!(
            names,
            [
                "tabla-insercion-con-indices",
                "tabla-busqueda-por-indice",
                "tabla-intervalos-de-indice",
            ]
        );
        assert_eq!(table_data::W30, Load::W30.number());
        assert_eq!(table_data::W32, Load::W32.number());
        // W30 starts empty; W31 and W32 each in a copy of W30's store, and only read.
        let starts: Vec<_> = indexes.iter().map(|l| l.start()).collect();
        let after = Start::After(Load::W30);
        assert_eq!(starts, [Start::Empty, after, after]);
        let read_only: Vec<_> = indexes.iter().filter(|l| l.read_only()).collect();
        assert_eq!(read_only, [&Load::W31, &Load::W32]);
        assert!(
            indexes
                .iter()
                .all(|l| l.is_table() && l.has_process() && !l.native_only())
        );
        // Only Krummi and Voron run them; the other engines say `no aplica` (IX15).
        for load in indexes {
            for engine in Engine::ALL {
                assert_eq!(
                    runs(engine, load),
                    matches!(engine, Engine::Krummi | Engine::Voron),
                    "{engine:?} {load:?}"
                );
            }
        }
        // K9: the size after W30 too, last.
        assert_eq!(Load::SIZED.len(), 13);
        assert_eq!(Load::SIZED[12], Load::W30);
        // The quantities of the table and of the reduced column.
        for (scale, rows, ranges) in [
            (Scale::Full, 1_000_000, 100_000),
            (Scale::Reduced, 10_000, 1_000),
        ] {
            let p = params(Load::W30, scale);
            assert_eq!((p.entries, p.batch), (rows, BATCH), "{scale:?}");
            assert_eq!(expected_operations(Load::W30, scale), Some(rows));
            // W31: one lookup per row.
            assert_eq!(params(Load::W31, scale).entries, rows);
            assert_eq!(expected_operations(Load::W31, scale), Some(rows));
            // W32: ranges of up to 100 rows; it counts the rows read, as W27.
            let p = params(Load::W32, scale);
            assert_eq!((p.entries, p.ranges, p.range_len), (rows, ranges, 100));
            assert_eq!(expected_operations(Load::W32, scale), None);
        }
    }

    // CU22 of queries-single-table.prd.md; K4, K7 and K11 of the benchmark PRD as annotated on 2026-11-28.
    #[test]
    fn query_loads_follow_the_queries_prd() {
        let queries = [Load::W33, Load::W34, Load::W35];
        assert_eq!(Load::ALL[32..35], queries);
        let ids: Vec<_> = queries.iter().map(|l| l.id()).collect();
        assert_eq!(ids, ["W33", "W34", "W35"]);
        assert_eq!(Load::from_id("W35"), Some(Load::W35));
        let names: Vec<_> = queries.iter().map(|l| l.name()).collect();
        assert_eq!(
            names,
            [
                "consulta-lecturas",
                "consulta-intervalos",
                "consulta-intervalos-de-indice",
            ]
        );
        // Each has its direct operation as its reference, and starts in that operation's store, only reading.
        let references: Vec<_> = queries.iter().map(|l| l.reference()).collect();
        assert_eq!(
            references,
            [Some(Load::W26), Some(Load::W27), Some(Load::W32)]
        );
        for load in queries {
            let reference = load.reference().unwrap();
            assert_eq!(load.start(), reference.start(), "{load:?}");
            assert!(
                load.read_only() && load.is_query() && load.has_process(),
                "{load:?}"
            );
            assert!(
                !load.native_only() && !Load::SIZED.contains(&load),
                "{load:?}"
            );
            // The threshold is against Krummi's direct operation, not Voron (K7 as annotated on 2026-11-28).
            assert_eq!(
                load.threshold_reference(),
                (reference, Engine::Krummi),
                "{load:?}"
            );
            // Only Krummi runs them: Voron and the other engines say `no aplica`.
            for engine in Engine::ALL {
                assert_eq!(
                    runs(engine, load),
                    engine == Engine::Krummi,
                    "{engine:?} {load:?}"
                );
            }
            // The quantities of the reference, also in the reduced run (K11).
            for scale in [Scale::Full, Scale::Reduced] {
                assert_eq!(params(load, scale), params(reference, scale), "{load:?}");
                assert_eq!(
                    expected_operations(load, scale),
                    expected_operations(reference, scale),
                    "{load:?}"
                );
            }
        }
        // Every other load is compared with Voron in the same load.
        for load in &Load::ALL[..32] {
            assert!(!load.is_query(), "{load:?}");
            assert_eq!(load.threshold_reference(), (*load, Engine::Voron));
        }
    }

    // TJ20 of queries-text-json.prd.md: the JSON path loads W36 and W37, last, with their direct operation and the
    // floor of a `string` column measured beside them.
    #[test]
    fn json_path_loads_follow_tj20() {
        let paths = [Load::W36, Load::W37];
        assert_eq!(Load::ALL[35..37], paths);
        let ids: Vec<_> = paths.iter().map(|l| l.id()).collect();
        assert_eq!(ids, ["W36", "W37"]);
        assert_eq!(Load::from_id("W37"), Some(Load::W37));
        let names: Vec<_> = paths.iter().map(|l| l.name()).collect();
        assert_eq!(
            names,
            ["consulta-ruta-json-temprana", "consulta-ruta-json-tardia"]
        );
        // One process, W36's, builds the table and measures both, as W12's measures W13.
        assert_eq!(Load::W36.printed(), [Load::W36, Load::W37]);
        assert_eq!(Load::W37.process(), Load::W36);
        assert!(Load::W36.has_process() && !Load::W37.has_process());
        assert_eq!(Load::W12.printed(), [Load::W12, Load::W13]);
        assert_eq!(Load::W7.printed(), [Load::W7]);
        for load in Load::ALL {
            if !matches!(
                load,
                Load::W12
                    | Load::W13
                    | Load::W36
                    | Load::W37
                    | Load::W38
                    | Load::W39
                    | Load::W40
                    | Load::W41
            ) {
                assert_eq!(load.printed(), [load], "{load:?}");
            }
        }
        for load in paths {
            assert_eq!(load.start(), Start::Empty, "{load:?}");
            assert!(load.read_only() && load.is_query() && load.is_json_path());
            assert!(!Load::SIZED.contains(&load) && !load.native_only());
            assert_eq!(load.reference(), None);
            assert_eq!(load.sides(), Side::ALL);
            // Only Krummi runs them: Voron and the other engines say `no aplica`.
            for engine in Engine::ALL {
                assert_eq!(runs(engine, load), engine == Engine::Krummi);
            }
            // 1,000,000 rows, 10,000 in the reduced run; each repetition scans every row once.
            for (scale, rows) in [(Scale::Full, 1_000_000), (Scale::Reduced, 10_000)] {
                assert_eq!(params(load, scale).entries, rows);
                assert_eq!(expected_operations(load, scale), Some(rows));
            }
        }
        for load in &Load::ALL[..35] {
            assert!(!load.is_json_path() && load.sides().is_empty(), "{load:?}");
        }
        assert!(Load::ALL[37..].iter().all(|l| !l.is_json_path()));
        assert_eq!(
            Side::ALL.map(Side::id),
            ["direct", "floor"],
            "the protocol's names"
        );
        assert_eq!(Side::from_id("floor"), Some(Side::Floor));
        assert_eq!(Side::from_id("suelo"), None);
    }

    // VQ16 of queries-vectors.prd.md: the nearest neighbour loads W38 and W39, after W37, with their direct operation
    // measured beside them, on a table of 100,000 rows (10,000 in the reduced run); NV7 of
    // tables-vector-kernels.prd.md: their cosine twins W40 and W41, last, likewise.
    #[test]
    fn nearest_loads_follow_vq16() {
        let nearest = [Load::W38, Load::W39, Load::W40, Load::W41];
        assert_eq!(Load::ALL.len(), 41);
        assert_eq!(Load::ALL[37..], nearest);
        let ids: Vec<_> = nearest.iter().map(|l| l.id()).collect();
        assert_eq!(ids, ["W38", "W39", "W40", "W41"]);
        assert_eq!(Load::from_id("W39"), Some(Load::W39));
        assert_eq!(Load::from_id("W41"), Some(Load::W41));
        assert_eq!(Load::from_id("W42"), None);
        let names: Vec<_> = nearest.iter().map(|l| l.name()).collect();
        assert_eq!(
            names,
            [
                "consulta-vecinos-exactos",
                "consulta-vecinos-aproximados",
                "consulta-vecinos-coseno-exactos",
                "consulta-vecinos-coseno-aproximados"
            ]
        );
        // One process, W38's, builds the table and its indexes and measures both; W40's likewise for W40 and W41.
        assert_eq!(Load::W38.printed(), [Load::W38, Load::W39]);
        assert_eq!(Load::W39.process(), Load::W38);
        assert!(Load::W38.has_process() && !Load::W39.has_process());
        assert!(Load::W39.printed().is_empty());
        assert_eq!(Load::W40.printed(), [Load::W40, Load::W41]);
        assert_eq!(Load::W41.process(), Load::W40);
        assert!(Load::W40.has_process() && !Load::W41.has_process());
        assert!(Load::W41.printed().is_empty());
        for load in nearest {
            assert_eq!(load.start(), Start::Empty, "{load:?}");
            assert!(load.read_only() && load.is_query() && load.is_nearest());
            assert!(!Load::SIZED.contains(&load) && !load.native_only());
            assert_eq!(load.reference(), None);
            // Only the direct operation beside it, which is its threshold's reference; no floor.
            assert_eq!(load.sides(), [Side::Direct]);
            // Only Krummi runs them: Voron and the other engines say `no aplica`.
            for engine in Engine::ALL {
                assert_eq!(runs(engine, load), engine == Engine::Krummi);
            }
            // 100,000 rows and 1,000 searches, 10,000 rows and 100 searches in the reduced run; a repetition counts
            // its searches.
            for (scale, rows, searches) in
                [(Scale::Full, 100_000, 1_000), (Scale::Reduced, 10_000, 100)]
            {
                let p = params(load, scale);
                assert_eq!((p.entries, p.searches), (rows, searches), "{scale:?}");
                assert_eq!(expected_operations(load, scale), Some(searches));
            }
        }
        // The reduced run's rows are no more than VI6's threshold, so W39 takes the exact path there; the full run's
        // are more, so it takes the approximate path, which W38's process checks of the direct operation and of the
        // statement (the worker's test runs only the reduced run).
        use crate::worker::vectors::approximate;
        const { assert!(NEAREST_ROWS_REDUCED <= EXACT_THRESHOLD && NEAREST_ROWS > EXACT_THRESHOLD) };
        assert!(approximate(Load::W39, Scale::Full));
        assert!(!approximate(Load::W39, Scale::Reduced));
        assert!(!approximate(Load::W38, Scale::Full) && !approximate(Load::W38, Scale::Reduced));
        // W40 and W41 likewise (NV7).
        assert!(approximate(Load::W41, Scale::Full));
        assert!(!approximate(Load::W41, Scale::Reduced));
        assert!(!approximate(Load::W40, Scale::Full) && !approximate(Load::W40, Scale::Reduced));
        for load in &Load::ALL[..37] {
            assert!(!load.is_nearest(), "{load:?}");
            assert_eq!(params(*load, Scale::Full).searches, 0, "{load:?}");
        }
    }

    #[test]
    fn table_quantities_are_those_of_the_table_loads() {
        for (scale, rows, ranges) in [
            (Scale::Full, 1_000_000, 100_000),
            (Scale::Reduced, 10_000, 1_000),
        ] {
            for load in [Load::W23, Load::W24, Load::W28, Load::W29] {
                let p = params(load, scale);
                assert_eq!((p.entries, p.batch), (rows, BATCH), "{load:?} {scale:?}");
                assert_eq!(expected_operations(load, scale), Some(rows));
            }
            // W25: one load with every row.
            let p = params(Load::W25, scale);
            assert_eq!((p.entries, p.batch), (rows, rows));
            assert_eq!(expected_operations(Load::W25, scale), Some(rows));
            // W26 reads every row of W23's table.
            assert_eq!(params(Load::W26, scale).entries, rows);
            assert_eq!(expected_operations(Load::W26, scale), Some(rows));
            // W27: ranges of up to 100 rows over W23's table; it counts the rows read, as W11.
            let p = params(Load::W27, scale);
            assert_eq!((p.entries, p.ranges, p.range_len), (rows, ranges, 100));
            assert_eq!(expected_operations(Load::W27, scale), None);
        }
    }

    // K4: W26–W29 all start in W23's store, so it stays until the last of them has run, and W31 and W32 in W30's;
    // W18, W20 and W22 release the store they start from at once.
    #[test]
    fn a_store_stays_until_the_last_load_that_starts_from_it() {
        let krummi: Vec<Load> = Load::ALL
            .into_iter()
            .filter(|&l| l.has_process() && runs(Engine::Krummi, l))
            .collect();
        let after = |load: Load| {
            let i = krummi.iter().position(|&l| l == load).unwrap();
            released(&krummi, i)
        };
        assert_eq!(after(Load::W1), [Load::W1]);
        assert_eq!(after(Load::W17), []);
        assert_eq!(after(Load::W18), [Load::W18, Load::W17]);
        assert_eq!(after(Load::W22), [Load::W22, Load::W21]);
        assert_eq!(after(Load::W23), []);
        for load in [Load::W26, Load::W27, Load::W28] {
            assert_eq!(after(load), [load], "{load:?}");
        }
        // W33 and W34 start from W23's store too, so it stays until W34 (K4 as annotated on 2026-11-28).
        assert_eq!(after(Load::W29), [Load::W29]);
        assert_eq!(after(Load::W33), [Load::W33]);
        assert_eq!(after(Load::W34), [Load::W34, Load::W23]);
        assert_eq!(after(Load::W24), [Load::W24]);
        // W30's store stays until W35, the last load that starts from it.
        assert_eq!(after(Load::W30), []);
        assert_eq!(after(Load::W31), [Load::W31]);
        assert_eq!(after(Load::W32), [Load::W32]);
        assert_eq!(after(Load::W35), [Load::W35, Load::W30]);
        // W36, W38 and W40 build their own stores, which nothing else starts from.
        assert_eq!(after(Load::W36), [Load::W36]);
        assert_eq!(after(Load::W38), [Load::W38]);
        assert_eq!(after(Load::W40), [Load::W40]);
        // Every store is released exactly once.
        let mut all: Vec<Load> = (0..krummi.len())
            .flat_map(|i| released(&krummi, i))
            .collect();
        all.sort();
        assert_eq!(all, krummi);
        // An engine without W23 (LMDB) never waits for it.
        let lmdb: Vec<Load> = Load::ALL
            .into_iter()
            .filter(|&l| l.has_process() && runs(Engine::Lmdb, l))
            .collect();
        assert_eq!(released(&lmdb, lmdb.len() - 1), [Load::W22, Load::W21]);
    }
}
