//! Slice 29 (printing): the files a print service takes.
//!
//! - **3MF**: a zip of XML with stored (uncompressed) entries, fixed timestamps and a fixed order,
//!   so the same script always gives the same bytes. Unit attribute `millimeter` or `micron`, one
//!   object per printed piece, optional `basematerials` for colours.
//! - **STL** (binary): one solid of every piece, in the stated unit (no unit in the file; the name
//!   says it).
//! - **OBJ** with an MTL for colours.

/// One printed piece: triangles over its own vertices, in file units, Z up.
#[derive(Debug, Clone)]
pub struct PrintObject {
    pub name: String,
    pub verts: Vec<[f64; 3]>,
    pub tris: Vec<[u32; 3]>,
    /// Colour slot of each triangle (index into the colour list), when colours are written.
    pub tri_colour: Vec<u32>,
}

/// A colour slot: a name and an sRGB colour.
#[derive(Debug, Clone)]
pub struct PrintColour {
    pub name: String,
    pub rgb: [u8; 3],
}

/// Number text with `decimals` places, trailing zeros removed (deterministic, no "-0").
pub fn fmt_num(v: f64, decimals: usize) -> String {
    let mut s = format!("{:.*}", decimals, v);
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".to_string();
    }
    s
}

fn xml_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

// ------------------------------------------------------------------ zip (stored)

fn crc32_table() -> &'static [u32; 256] {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *slot = c;
        }
        t
    })
}

pub fn crc32(data: &[u8]) -> u32 {
    let t = crc32_table();
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = t[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

/// A zip archive of stored entries in the given order, dated 1980-01-01 00:00.
pub fn zip_stored(entries: &[(&str, &[u8])]) -> Vec<u8> {
    const DOS_TIME: u16 = 0;
    const DOS_DATE: u16 = (1 << 5) | 1; // 1980-01-01
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let nb = name.as_bytes();
        // Local file header.
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&DOS_TIME.to_le_bytes());
        out.extend_from_slice(&DOS_DATE.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(nb);
        out.extend_from_slice(data);
        // Central directory entry.
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&DOS_TIME.to_le_bytes());
        central.extend_from_slice(&DOS_DATE.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(nb);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Read back the stored entries of a zip written by `zip_stored` (for tests and checks).
pub fn unzip_stored(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    let mut p = 0usize;
    let rd16 = |d: &[u8], o: usize| u16::from_le_bytes([d[o], d[o + 1]]) as usize;
    let rd32 = |d: &[u8], o: usize| u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]) as usize;
    while p + 30 <= data.len() && rd32(data, p) == 0x0403_4b50 {
        let method = rd16(data, p + 8);
        let crc = rd32(data, p + 14) as u32;
        let size = rd32(data, p + 18);
        let nlen = rd16(data, p + 26);
        let xlen = rd16(data, p + 28);
        if method != 0 {
            return Err("compressed entry".into());
        }
        let name = String::from_utf8_lossy(&data[p + 30..p + 30 + nlen]).to_string();
        let start = p + 30 + nlen + xlen;
        let body = data.get(start..start + size).ok_or("truncated zip")?.to_vec();
        if crc32(&body) != crc {
            return Err(format!("bad crc for {name}"));
        }
        out.push((name, body));
        p = start + size;
    }
    Ok(out)
}

// ------------------------------------------------------------------ 3MF

pub fn unit_attr(micron: bool) -> &'static str {
    if micron {
        "micron"
    } else {
        "millimeter"
    }
}

/// Decimal places that keep 1 nm in the file's unit.
pub fn unit_decimals(micron: bool) -> usize {
    if micron {
        3
    } else {
        6
    }
}

pub fn write_3mf(
    title: &str,
    application: &str,
    objects: &[PrintObject],
    colours: Option<&[PrintColour]>,
    micron: bool,
) -> Vec<u8> {
    let dec = unit_decimals(micron);
    let mut x = String::new();
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.push_str(&format!(
        "<model unit=\"{}\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n",
        unit_attr(micron)
    ));
    x.push_str(&format!(" <metadata name=\"Title\">{}</metadata>\n", xml_escape(title)));
    x.push_str(&format!(" <metadata name=\"Application\">{}</metadata>\n", xml_escape(application)));
    x.push_str(" <resources>\n");
    let mut next_id = 1usize;
    let mat_id = match colours {
        Some(cols) if !cols.is_empty() => {
            let id = next_id;
            next_id += 1;
            x.push_str(&format!("  <basematerials id=\"{id}\">\n"));
            for c in cols {
                x.push_str(&format!(
                    "   <base name=\"{}\" displaycolor=\"#{:02X}{:02X}{:02X}FF\"/>\n",
                    xml_escape(&c.name),
                    c.rgb[0],
                    c.rgb[1],
                    c.rgb[2]
                ));
            }
            x.push_str("  </basematerials>\n");
            Some(id)
        }
        _ => None,
    };
    let mut ids = Vec::new();
    for obj in objects {
        let id = next_id;
        next_id += 1;
        ids.push(id);
        match mat_id {
            Some(mid) => {
                let first = obj.tri_colour.first().copied().unwrap_or(0);
                x.push_str(&format!(
                    "  <object id=\"{id}\" type=\"model\" name=\"{}\" pid=\"{mid}\" pindex=\"{first}\">\n",
                    xml_escape(&obj.name)
                ));
            }
            None => {
                x.push_str(&format!("  <object id=\"{id}\" type=\"model\" name=\"{}\">\n", xml_escape(&obj.name)));
            }
        }
        x.push_str("   <mesh>\n    <vertices>\n");
        for v in &obj.verts {
            x.push_str("     <vertex x=\"");
            x.push_str(&fmt_num(v[0], dec));
            x.push_str("\" y=\"");
            x.push_str(&fmt_num(v[1], dec));
            x.push_str("\" z=\"");
            x.push_str(&fmt_num(v[2], dec));
            x.push_str("\"/>\n");
        }
        x.push_str("    </vertices>\n    <triangles>\n");
        for (ti, t) in obj.tris.iter().enumerate() {
            match mat_id {
                Some(mid) => {
                    let c = obj.tri_colour.get(ti).copied().unwrap_or(0);
                    x.push_str(&format!(
                        "     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\" pid=\"{mid}\" p1=\"{c}\"/>\n",
                        t[0], t[1], t[2]
                    ));
                }
                None => {
                    x.push_str(&format!("     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>\n", t[0], t[1], t[2]));
                }
            }
        }
        x.push_str("    </triangles>\n   </mesh>\n  </object>\n");
    }
    x.push_str(" </resources>\n <build>\n");
    for id in ids {
        x.push_str(&format!("  <item objectid=\"{id}\"/>\n"));
    }
    x.push_str(" </build>\n</model>\n");
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\n</Types>\n";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n <Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\n</Relationships>\n";
    zip_stored(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", rels.as_bytes()),
        ("3D/3dmodel.model", x.as_bytes()),
    ])
}

// ------------------------------------------------------------------ STL

pub fn write_stl(title: &str, objects: &[PrintObject]) -> Vec<u8> {
    let count: usize = objects.iter().map(|o| o.tris.len()).sum();
    let mut out = Vec::with_capacity(84 + count * 50);
    let mut header = format!("meshwright binary STL: {title}");
    header.truncate(80);
    let mut hb = header.into_bytes();
    hb.resize(80, b' ');
    out.extend_from_slice(&hb);
    out.extend_from_slice(&(count as u32).to_le_bytes());
    for o in objects {
        for t in &o.tris {
            let a = o.verts[t[0] as usize];
            let b = o.verts[t[1] as usize];
            let c = o.verts[t[2] as usize];
            let n = crate::print_solid::cross3(crate::print_solid::sub3(b, a), crate::print_solid::sub3(c, a));
            let l = crate::print_solid::len3(n);
            let n = if l > 0.0 { [n[0] / l, n[1] / l, n[2] / l] } else { [0.0, 0.0, 0.0] };
            for vv in [n, a, b, c] {
                for k in 0..3 {
                    out.extend_from_slice(&(vv[k] as f32).to_le_bytes());
                }
            }
            out.extend_from_slice(&0u16.to_le_bytes());
        }
    }
    out
}

// ------------------------------------------------------------------ OBJ + MTL

/// `(obj text, mtl text)`; the OBJ points at `mtl_name` when colours are given.
pub fn write_obj(
    title: &str,
    application: &str,
    objects: &[PrintObject],
    colours: Option<&[PrintColour]>,
    mtl_name: &str,
    micron: bool,
) -> (String, Option<String>) {
    let dec = unit_decimals(micron);
    let mut s = String::new();
    s.push_str(&format!("# {application}: {title}, unit {}, Z up\n", unit_attr(micron)));
    let cols = colours.filter(|c| !c.is_empty());
    if cols.is_some() {
        s.push_str(&format!("mtllib {mtl_name}\n"));
    }
    let mut base = 1usize;
    for o in objects {
        s.push_str(&format!("o {}\n", o.name.replace(char::is_whitespace, "_")));
        for v in &o.verts {
            s.push_str("v ");
            s.push_str(&fmt_num(v[0], dec));
            s.push(' ');
            s.push_str(&fmt_num(v[1], dec));
            s.push(' ');
            s.push_str(&fmt_num(v[2], dec));
            s.push('\n');
        }
        let mut current: Option<u32> = None;
        for (ti, t) in o.tris.iter().enumerate() {
            if let Some(cl) = cols {
                let c = o.tri_colour.get(ti).copied().unwrap_or(0);
                if current != Some(c) {
                    let name = cl.get(c as usize).map(|x| x.name.as_str()).unwrap_or("colour");
                    s.push_str(&format!("usemtl {name}\n"));
                    current = Some(c);
                }
            }
            s.push_str(&format!(
                "f {} {} {}\n",
                t[0] as usize + base,
                t[1] as usize + base,
                t[2] as usize + base
            ));
        }
        base += o.verts.len();
    }
    let mtl = cols.map(|cl| {
        let mut m = format!("# {application}: colours of {title}\n");
        for c in cl {
            m.push_str(&format!(
                "newmtl {}\nKd {} {} {}\nKa 0 0 0\nKs 0 0 0\nd 1\nillum 1\n",
                c.name,
                fmt_num(c.rgb[0] as f64 / 255.0, 4),
                fmt_num(c.rgb[1] as f64 / 255.0, 4),
                fmt_num(c.rgb[2] as f64 / 255.0, 4)
            ));
        }
        m
    });
    (s, mtl)
}
