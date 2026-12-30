//! Just enough of the protobuf wire format to read the metrics and the log records of an OTLP
//! request.

/// One field of a message: its number and, for a length-delimited field, its bytes.
#[derive(Clone, Debug)]
pub struct WireField {
    /// The field number.
    pub number: u64,
    /// The bytes of a length-delimited field; empty for any other.
    pub bytes: Vec<u8>,
    /// The value of a varint field; zero for any other.
    pub varint: u64,
    /// The value of a 64-bit field; zero for any other.
    pub fixed64: u64,
}

fn varint(bytes: &[u8], position: &mut usize) -> u64 {
    let mut value = 0;
    let mut shift = 0;
    loop {
        let byte = bytes[*position];
        *position += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return value;
        }
        shift += 7;
    }
}

/// The fields of the message `bytes`, in order.
pub fn fields(bytes: &[u8]) -> Vec<WireField> {
    let mut position = 0;
    let mut found = Vec::new();
    while position < bytes.len() {
        let key = varint(bytes, &mut position);
        let (number, wire) = (key >> 3, key & 7);
        let mut field = WireField {
            number,
            bytes: Vec::new(),
            varint: 0,
            fixed64: 0,
        };
        match wire {
            0 => field.varint = varint(bytes, &mut position),
            1 => {
                let eight: [u8; 8] = bytes[position..position + 8].try_into().unwrap();
                field.fixed64 = u64::from_le_bytes(eight);
                position += 8;
            }
            2 => {
                let length = usize::try_from(varint(bytes, &mut position)).unwrap();
                field.bytes = bytes[position..position + length].to_vec();
                position += length;
            }
            5 => position += 4,
            _ => panic!("unexpected wire type {wire}"),
        }
        found.push(field);
    }
    found
}

/// The length-delimited fields `number` of `bytes`.
pub fn messages(bytes: &[u8], number: u64) -> Vec<Vec<u8>> {
    fields(bytes)
        .into_iter()
        .filter(|field| field.number == number)
        .map(|field| field.bytes)
        .collect()
}

/// The boundaries of the buckets (7) of each data point of the histograms of the
/// `ExportMetricsServiceRequest` `request`, as [`exported_metrics`] walks it.
pub fn exported_boundaries(request: &[u8]) -> Vec<Vec<f64>> {
    let nested = |outer: Vec<Vec<u8>>, number| -> Vec<Vec<u8>> {
        let inner = outer.iter().flat_map(|message| messages(message, number));
        inner.collect()
    };
    let histograms = [2, 2, 9, 1].into_iter().fold(messages(request, 1), nested);
    let boundaries = |point: &Vec<u8>| {
        let packed = messages(point, 7).concat();
        let (doubles, rest) = packed.as_chunks::<8>();
        assert!(rest.is_empty(), "a boundary has 8 bytes");
        doubles
            .iter()
            .map(|eight| f64::from_le_bytes(*eight))
            .collect()
    };
    histograms.iter().map(boundaries).collect()
}

/// One metric of an export: its name, its type and the label keys of its data points.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ExportedMetric {
    /// The name.
    pub name: String,
    /// `counter`, `gauge` or `histogram`.
    pub metric_type: &'static str,
    /// The keys of the labels of each data point.
    pub labels: Vec<Vec<String>>,
}

fn label_keys(point: &[u8], attributes_field: u64) -> Vec<String> {
    messages(point, attributes_field)
        .iter()
        .map(|pair| String::from_utf8(messages(pair, 1).remove(0)).unwrap())
        .collect()
}

/// The metrics of an `ExportMetricsServiceRequest`: resource metrics (1), scope metrics (2),
/// metrics (2); a metric has its name (1), and a gauge (5), a sum (7) or a histogram (9) whose
/// data points (1) carry their attributes in field 7, or 9 for a histogram.
pub fn exported_metrics(request: &[u8]) -> Vec<ExportedMetric> {
    let mut found = Vec::new();
    for resource in messages(request, 1) {
        for scope in messages(&resource, 2) {
            for metric in messages(&scope, 2) {
                let name = String::from_utf8(messages(&metric, 1).remove(0)).unwrap();
                let (metric_type, data, attributes) =
                    [("gauge", 5, 7), ("counter", 7, 7), ("histogram", 9, 9)]
                        .into_iter()
                        .find_map(|(kind, number, attributes)| {
                            messages(&metric, number)
                                .pop()
                                .map(|data| (kind, data, attributes))
                        })
                        .unwrap();
                if metric_type == "counter" {
                    let monotonic = fields(&data)
                        .iter()
                        .any(|field| field.number == 3 && field.varint == 1);
                    assert!(monotonic, "{name} is a monotonic sum");
                }
                let labels = messages(&data, 1)
                    .iter()
                    .map(|point| label_keys(point, attributes))
                    .collect();
                found.push(ExportedMetric {
                    name,
                    metric_type,
                    labels,
                });
            }
        }
    }
    found
}

/// A span of an `ExportTraceServiceRequest`.
#[derive(Debug)]
pub struct ReceivedSpan {
    /// Its trace, in hexadecimal.
    pub trace: String,
    /// Its identifier, in hexadecimal.
    pub id: String,
    /// The identifier of its parent, empty without one.
    pub parent: String,
    /// The name.
    pub name: String,
    /// When it started and ended, in nanoseconds since the Unix epoch.
    pub times: (u64, u64),
}

fn hexadecimal(bytes: &[u8]) -> String {
    let digits = bytes.iter().map(|byte| format!("{byte:02x}"));
    digits.collect::<Vec<_>>().concat()
}

/// The spans of an `ExportTraceServiceRequest`: resource spans (1), scope spans (2), spans (2);
/// a span has its trace (1), its identifier (2), its parent (4), its name (5), its start (7) and
/// its end (8).
pub fn exported_spans(request: &[u8]) -> Vec<ReceivedSpan> {
    let scopes = messages(request, 1).into_iter();
    let scopes = scopes.flat_map(|resource| messages(&resource, 2));
    let spans = scopes.flat_map(|scope| messages(&scope, 2));
    let received = spans.map(|span| {
        let bytes = |number| messages(&span, number).pop().unwrap_or_default();
        let time = |number| {
            let fields = fields(&span);
            let field = fields.iter().find(|field| field.number == number);
            field.unwrap().fixed64
        };
        ReceivedSpan {
            trace: hexadecimal(&bytes(1)),
            id: hexadecimal(&bytes(2)),
            parent: hexadecimal(&bytes(4)),
            name: String::from_utf8(bytes(5)).unwrap(),
            times: (time(7), time(8)),
        }
    });
    received.collect()
}
