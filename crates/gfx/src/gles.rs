//! GLES 2/3 → WGSL shader translator and state machine with software
//! rasterizer fallback (plan Fase 6, ADR-5, risk R6 mitigation).
//!
//! Clean-room: follows public OpenGL ES Shading Language and WebGPU Shading
//! Language specifications only.

use std::collections::HashMap;

use crate::Framebuffer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderStage {
    Vertex,
    Fragment,
}

#[derive(Debug, Clone)]
pub struct ShaderObject {
    pub id: u32,
    pub stage: ShaderStage,
    pub glsl_source: String,
    pub wgsl_source: Option<String>,
    pub compiled: bool,
    pub info_log: String,
}

#[derive(Debug, Clone)]
pub struct ProgramObject {
    pub id: u32,
    pub vertex_shader: Option<u32>,
    pub fragment_shader: Option<u32>,
    pub linked: bool,
    pub wgsl_module: Option<String>,
    pub info_log: String,
}

#[derive(Debug, Clone)]
pub struct Texture2D {
    pub id: u32,
    pub width: u32,
    pub height: u32,
    /// Row-major RGBA8 bytes.
    pub data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct GlBuffer {
    pub id: u32,
    pub target: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
pub struct Vertex2D {
    pub x: f32,
    pub y: f32,
    pub color: u32,
}

/// Translate a subset of GLSL ES 1.00 / 3.00 into WGSL suitable for `wgpu`.
///
/// Handles:
/// - `#version` and `precision ...;` stripping
/// - `attribute` / `varying` / `uniform` / `in` / `out` extraction
/// - Core GLSL type mapping (`float`→`f32`, `int`→`i32`, `bool`→`bool`,
///   `vec2..4`→`vec2..4<f32>`, `ivec2..4`→`vec2..4<i32>`, `mat4`→`mat4x4<f32>`)
/// - `texture2D(tex, uv)` → `textureSample(tex, tex_samp, uv)`
/// - `gl_Position` and `gl_FragColor` output mapping
pub fn translate_glsl_es_to_wgsl(stage: ShaderStage, source: &str) -> Result<String, String> {
    let mut uniforms: Vec<(String, String)> = Vec::new();
    let mut inputs: Vec<(String, String)> = Vec::new();
    let mut outputs: Vec<(String, String)> = Vec::new();
    let mut textures: Vec<String> = Vec::new();
    let mut body_lines: Vec<String> = Vec::new();
    let mut in_main = false;
    let mut brace_depth: i32 = 0;

    for raw in source.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with("#version") {
            continue;
        }
        if line.starts_with("precision ") {
            continue;
        }
        if !in_main {
            if let Some(rest) = line.strip_prefix("uniform ") {
                if let Some((ty, name)) = parse_decl(rest) {
                    if ty == "sampler2D" {
                        textures.push(name);
                    } else {
                        uniforms.push((map_glsl_type(&ty), name));
                    }
                    continue;
                }
            }
            if let Some(rest) = line
                .strip_prefix("attribute ")
                .or_else(|| line.strip_prefix("in "))
            {
                if let Some((ty, name)) = parse_decl(rest) {
                    inputs.push((map_glsl_type(&ty), name));
                    continue;
                }
            }
            if let Some(rest) = line
                .strip_prefix("varying ")
                .or_else(|| line.strip_prefix("out "))
            {
                if let Some((ty, name)) = parse_decl(rest) {
                    if stage == ShaderStage::Vertex {
                        outputs.push((map_glsl_type(&ty), name));
                    } else {
                        inputs.push((map_glsl_type(&ty), name));
                    }
                    continue;
                }
            }
            if line.contains("void main") {
                in_main = true;
                brace_depth += line.chars().filter(|&c| c == '{').count() as i32;
                brace_depth -= line.chars().filter(|&c| c == '}').count() as i32;
                continue;
            }
            // Non-main helper lines are preserved as-is after type rewriting.
            body_lines.push(rewrite_glsl_expr(line, &textures));
            continue;
        }

        let opens = line.chars().filter(|&c| c == '{').count() as i32;
        let closes = line.chars().filter(|&c| c == '}').count() as i32;
        brace_depth += opens - closes;
        if brace_depth <= 0 {
            in_main = false;
            continue;
        }
        body_lines.push(rewrite_glsl_expr(line, &textures));
    }

    let mut out = String::new();
    // Uniform struct
    if !uniforms.is_empty() {
        out.push_str("struct Uniforms {\n");
        for (ty, name) in &uniforms {
            out.push_str(&format!("    {name}: {ty},\n"));
        }
        out.push_str("};\n@group(0) @binding(0) var<uniform> u: Uniforms;\n");
    }
    let mut binding = if uniforms.is_empty() { 0 } else { 1 };
    for tex in &textures {
        out.push_str(&format!(
            "@group(0) @binding({binding}) var {tex}: texture_2d<f32>;\n"
        ));
        binding += 1;
        out.push_str(&format!(
            "@group(0) @binding({binding}) var {tex}_samp: sampler;\n"
        ));
        binding += 1;
    }

    match stage {
        ShaderStage::Vertex => {
            out.push_str("struct VertexInput {\n");
            for (i, (ty, name)) in inputs.iter().enumerate() {
                out.push_str(&format!("    @location({i}) {name}: {ty},\n"));
            }
            out.push_str("};\nstruct VertexOutput {\n");
            out.push_str("    @builtin(position) position: vec4<f32>,\n");
            for (i, (ty, name)) in outputs.iter().enumerate() {
                out.push_str(&format!("    @location({i}) {name}: {ty},\n"));
            }
            out.push_str("};\n@vertex\nfn vs_main(in: VertexInput) -> VertexOutput {\n");
            out.push_str("    var out: VertexOutput;\n");
            for line in body_lines {
                let mut l = line.replace("gl_Position", "out.position");
                for (_, name) in &outputs {
                    l = replace_ident(&l, name, &format!("out.{name}"));
                }
                for (_, name) in &inputs {
                    l = replace_ident(&l, name, &format!("in.{name}"));
                }
                for (_, name) in &uniforms {
                    l = replace_ident(&l, name, &format!("u.{name}"));
                }
                out.push_str(&format!("    {l}\n"));
            }
            out.push_str("    return out;\n}\n");
        }
        ShaderStage::Fragment => {
            out.push_str("struct FragmentInput {\n");
            for (i, (ty, name)) in inputs.iter().enumerate() {
                out.push_str(&format!("    @location({i}) {name}: {ty},\n"));
            }
            out.push_str(
                "};\n@fragment\nfn fs_main(in: FragmentInput) -> @location(0) vec4<f32> {\n",
            );
            out.push_str("    var frag_color: vec4<f32> = vec4<f32>(0.0, 0.0, 0.0, 1.0);\n");
            for line in body_lines {
                let mut l = line.replace("gl_FragColor", "frag_color");
                for (_, name) in &inputs {
                    l = replace_ident(&l, name, &format!("in.{name}"));
                }
                for (_, name) in &uniforms {
                    l = replace_ident(&l, name, &format!("u.{name}"));
                }
                out.push_str(&format!("    {l}\n"));
            }
            out.push_str("    return frag_color;\n}\n");
        }
    }

    if out.is_empty() {
        return Err("empty GLSL source".into());
    }
    Ok(out)
}

fn parse_decl(rest: &str) -> Option<(String, String)> {
    let trimmed = rest.trim().trim_end_matches(';').trim();
    let mut parts = trimmed.split_whitespace();
    let ty = parts.next()?.to_string();
    let name = parts.next()?.trim_end_matches(';').to_string();
    Some((ty, name))
}

fn map_glsl_type(ty: &str) -> String {
    match ty {
        "float" => "f32".into(),
        "int" => "i32".into(),
        "uint" => "u32".into(),
        "bool" => "bool".into(),
        "vec2" => "vec2<f32>".into(),
        "vec3" => "vec3<f32>".into(),
        "vec4" => "vec4<f32>".into(),
        "ivec2" => "vec2<i32>".into(),
        "ivec3" => "vec3<i32>".into(),
        "ivec4" => "vec4<i32>".into(),
        "uvec2" => "vec2<u32>".into(),
        "uvec3" => "vec3<u32>".into(),
        "uvec4" => "vec4<u32>".into(),
        "mat2" => "mat2x2<f32>".into(),
        "mat3" => "mat3x3<f32>".into(),
        "mat4" => "mat4x4<f32>".into(),
        other => other.to_string(),
    }
}

fn rewrite_glsl_expr(line: &str, textures: &[String]) -> String {
    let mut s = line.to_string();
    for (glsl_t, wgsl_t) in [
        ("vec4(", "vec4<f32>("),
        ("vec3(", "vec3<f32>("),
        ("vec2(", "vec2<f32>("),
        ("mat4(", "mat4x4<f32>("),
    ] {
        s = s.replace(glsl_t, wgsl_t);
    }
    // Rewrite local declarations like `float x = ...;` -> `var x: f32 = ...;`
    for (glsl_kw, wgsl_ty) in [
        ("float ", "f32"),
        ("int ", "i32"),
        ("vec4 ", "vec4<f32>"),
        ("vec3 ", "vec3<f32>"),
        ("vec2 ", "vec2<f32>"),
    ] {
        if let Some(rest) = s.strip_prefix(glsl_kw) {
            if let Some((lhs, rhs)) = rest.split_once('=') {
                s = format!("var {}: {wgsl_ty} = {}", lhs.trim(), rhs.trim());
                break;
            }
        }
    }
    for tex in textures {
        let needle = format!("texture2D({tex},");
        if s.contains(&needle) {
            let repl = format!("textureSample({tex}, {tex}_samp,");
            s = s.replace(&needle, &repl);
        }
        let needle_space = format!("texture2D({tex} ,");
        if s.contains(&needle_space) {
            let repl = format!("textureSample({tex}, {tex}_samp,");
            s = s.replace(&needle_space, &repl);
        }
    }
    s
}

fn replace_ident(haystack: &str, ident: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(haystack.len());
    let bytes = haystack.as_bytes();
    let ident_bytes = ident.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if haystack[i..].starts_with(ident) {
            let prev_ok = i == 0 || !is_ident_char(bytes[i - 1]);
            let next_idx = i + ident_bytes.len();
            let next_ok = next_idx >= bytes.len() || !is_ident_char(bytes[next_idx]);
            // Avoid double-prefixing `out.x`, `in.x`, `u.x`, or `var x:`.
            let preceded_by_dot = i > 0 && bytes[i - 1] == b'.';
            if prev_ok && next_ok && !preceded_by_dot {
                out.push_str(replacement);
                i = next_idx;
                continue;
            }
        }
        let ch = haystack[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Software-backed GLES 2/3 context with WGSL shader translation.
pub struct GlesContext {
    next_id: u32,
    pub clear_color: [f32; 4],
    pub viewport: (i32, i32, u32, u32),
    pub blend_enabled: bool,
    pub depth_test_enabled: bool,
    pub active_program: Option<u32>,
    pub bound_texture: Option<u32>,
    pub shaders: HashMap<u32, ShaderObject>,
    pub programs: HashMap<u32, ProgramObject>,
    pub textures: HashMap<u32, Texture2D>,
    pub buffers: HashMap<u32, GlBuffer>,
    pub framebuffer: Framebuffer,
}

impl GlesContext {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            next_id: 1,
            clear_color: [0.0, 0.0, 0.0, 1.0],
            viewport: (0, 0, width, height),
            blend_enabled: false,
            depth_test_enabled: false,
            active_program: None,
            bound_texture: None,
            shaders: HashMap::new(),
            programs: HashMap::new(),
            textures: HashMap::new(),
            buffers: HashMap::new(),
            framebuffer: Framebuffer::new(width, height, 0xFF00_0000),
        }
    }

    fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn viewport(&mut self, x: i32, y: i32, w: u32, h: u32) {
        self.viewport = (x, y, w, h);
    }

    pub fn clear_color(&mut self, r: f32, g: f32, b: f32, a: f32) {
        self.clear_color = [
            r.clamp(0.0, 1.0),
            g.clamp(0.0, 1.0),
            b.clamp(0.0, 1.0),
            a.clamp(0.0, 1.0),
        ];
    }

    pub fn clear(&mut self) {
        let r = (self.clear_color[0] * 255.0).round() as u32;
        let g = (self.clear_color[1] * 255.0).round() as u32;
        let b = (self.clear_color[2] * 255.0).round() as u32;
        let a = (self.clear_color[3] * 255.0).round() as u32;
        self.framebuffer.clear((a << 24) | (r << 16) | (g << 8) | b);
    }

    pub fn create_shader(&mut self, stage: ShaderStage) -> u32 {
        let id = self.alloc_id();
        self.shaders.insert(
            id,
            ShaderObject {
                id,
                stage,
                glsl_source: String::new(),
                wgsl_source: None,
                compiled: false,
                info_log: String::new(),
            },
        );
        id
    }

    pub fn shader_source(&mut self, shader_id: u32, source: &str) {
        if let Some(sh) = self.shaders.get_mut(&shader_id) {
            sh.glsl_source = source.to_string();
        }
    }

    pub fn compile_shader(&mut self, shader_id: u32) -> Result<String, String> {
        let sh = self
            .shaders
            .get_mut(&shader_id)
            .ok_or_else(|| format!("unknown shader {shader_id}"))?;
        match translate_glsl_es_to_wgsl(sh.stage, &sh.glsl_source) {
            Ok(wgsl) => {
                sh.compiled = true;
                sh.wgsl_source = Some(wgsl.clone());
                sh.info_log.clear();
                Ok(wgsl)
            }
            Err(e) => {
                sh.compiled = false;
                sh.info_log = e.clone();
                Err(e)
            }
        }
    }

    pub fn create_program(&mut self) -> u32 {
        let id = self.alloc_id();
        self.programs.insert(
            id,
            ProgramObject {
                id,
                vertex_shader: None,
                fragment_shader: None,
                linked: false,
                wgsl_module: None,
                info_log: String::new(),
            },
        );
        id
    }

    pub fn attach_shader(&mut self, program_id: u32, shader_id: u32) -> Result<(), String> {
        let stage = self
            .shaders
            .get(&shader_id)
            .ok_or_else(|| format!("unknown shader {shader_id}"))?
            .stage;
        let prog = self
            .programs
            .get_mut(&program_id)
            .ok_or_else(|| format!("unknown program {program_id}"))?;
        match stage {
            ShaderStage::Vertex => prog.vertex_shader = Some(shader_id),
            ShaderStage::Fragment => prog.fragment_shader = Some(shader_id),
        }
        Ok(())
    }

    pub fn link_program(&mut self, program_id: u32) -> Result<String, String> {
        let (vs_id, fs_id) = {
            let p = self
                .programs
                .get(&program_id)
                .ok_or_else(|| format!("unknown program {program_id}"))?;
            (p.vertex_shader, p.fragment_shader)
        };
        let vs_wgsl = vs_id
            .and_then(|id| self.shaders.get(&id))
            .and_then(|s| s.wgsl_source.clone())
            .ok_or_else(|| "missing compiled vertex shader".to_string())?;
        let fs_wgsl = fs_id
            .and_then(|id| self.shaders.get(&id))
            .and_then(|s| s.wgsl_source.clone())
            .ok_or_else(|| "missing compiled fragment shader".to_string())?;
        let combined = format!("{vs_wgsl}\n{fs_wgsl}");
        let prog = self.programs.get_mut(&program_id).unwrap();
        prog.linked = true;
        prog.wgsl_module = Some(combined.clone());
        Ok(combined)
    }

    pub fn use_program(&mut self, program_id: Option<u32>) {
        self.active_program = program_id;
    }

    pub fn gen_texture(&mut self) -> u32 {
        let id = self.alloc_id();
        self.textures.insert(
            id,
            Texture2D {
                id,
                width: 0,
                height: 0,
                data: Vec::new(),
            },
        );
        id
    }

    pub fn bind_texture(&mut self, tex_id: Option<u32>) {
        self.bound_texture = tex_id;
    }

    pub fn tex_image_2d(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
        let id = self
            .bound_texture
            .ok_or_else(|| "no texture bound".to_string())?;
        let expected = (width * height * 4) as usize;
        if rgba.len() != expected {
            return Err(format!(
                "texture size mismatch: got {} expected {}",
                rgba.len(),
                expected
            ));
        }
        let tex = self
            .textures
            .get_mut(&id)
            .ok_or_else(|| format!("unknown texture {id}"))?;
        tex.width = width;
        tex.height = height;
        tex.data = rgba.to_vec();
        Ok(())
    }

    pub fn gen_buffer(&mut self) -> u32 {
        let id = self.alloc_id();
        self.buffers.insert(
            id,
            GlBuffer {
                id,
                target: 0,
                data: Vec::new(),
            },
        );
        id
    }

    pub fn buffer_data(&mut self, buffer_id: u32, target: u32, data: &[u8]) -> Result<(), String> {
        let buf = self
            .buffers
            .get_mut(&buffer_id)
            .ok_or_else(|| format!("unknown buffer {buffer_id}"))?;
        buf.target = target;
        buf.data = data.to_vec();
        Ok(())
    }

    /// Software fallback triangle rasterizer (normalized device coordinates `-1..1`).
    pub fn draw_triangles(&mut self, verts: &[Vertex2D]) {
        let (_, _, vw, vh) = self.viewport;
        let to_screen = |v: &Vertex2D| -> (f32, f32) {
            let sx = (v.x * 0.5 + 0.5) * vw as f32;
            let sy = (1.0 - (v.y * 0.5 + 0.5)) * vh as f32;
            (sx, sy)
        };
        for tri in verts.chunks_exact(3) {
            let (ax, ay) = to_screen(&tri[0]);
            let (bx, by) = to_screen(&tri[1]);
            let (cx, cy) = to_screen(&tri[2]);
            let min_x = ax.min(bx).min(cx).floor().max(0.0) as i32;
            let max_x = ax.max(bx).max(cx).ceil().min(self.framebuffer.width as f32) as i32;
            let min_y = ay.min(by).min(cy).floor().max(0.0) as i32;
            let max_y = ay
                .max(by)
                .max(cy)
                .ceil()
                .min(self.framebuffer.height as f32) as i32;
            let area = edge(ax, ay, bx, by, cx, cy);
            if area.abs() < 1e-6 {
                continue;
            }
            for py in min_y..max_y {
                for px in min_x..max_x {
                    let fx = px as f32 + 0.5;
                    let fy = py as f32 + 0.5;
                    let w0 = edge(bx, by, cx, cy, fx, fy) / area;
                    let w1 = edge(cx, cy, ax, ay, fx, fy) / area;
                    let w2 = edge(ax, ay, bx, by, fx, fy) / area;
                    if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                        let color =
                            blend_argb(tri[0].color, tri[1].color, tri[2].color, w0, w1, w2);
                        self.framebuffer.set_pixel(px, py, color);
                    }
                }
            }
        }
    }

    pub fn read_pixels_rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.framebuffer.pixels.len() * 4);
        for &p in &self.framebuffer.pixels {
            out.push(((p >> 16) & 0xff) as u8);
            out.push(((p >> 8) & 0xff) as u8);
            out.push((p & 0xff) as u8);
            out.push(((p >> 24) & 0xff) as u8);
        }
        out
    }
}

fn edge(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

fn blend_argb(c0: u32, c1: u32, c2: u32, w0: f32, w1: f32, w2: f32) -> u32 {
    let ch = |shift: u32| -> u32 {
        let v = ((c0 >> shift) & 0xff) as f32 * w0
            + ((c1 >> shift) & 0xff) as f32 * w1
            + ((c2 >> shift) & 0xff) as f32 * w2;
        v.round().clamp(0.0, 255.0) as u32
    };
    (ch(24) << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_glsl_es_vertex_and_fragment_to_wgsl() {
        let vs = r#"
            #version 100
            uniform mat4 uMvp;
            attribute vec4 aPos;
            attribute vec2 aUv;
            varying vec2 vUv;
            void main() {
                vUv = aUv;
                gl_Position = uMvp * aPos;
            }
        "#;
        let fs = r#"
            precision mediump float;
            uniform sampler2D uTex;
            varying vec2 vUv;
            void main() {
                gl_FragColor = texture2D(uTex, vUv);
            }
        "#;
        let mut gl = GlesContext::new(64, 64);
        let vs_id = gl.create_shader(ShaderStage::Vertex);
        gl.shader_source(vs_id, vs);
        let vs_wgsl = gl.compile_shader(vs_id).unwrap();
        assert!(vs_wgsl.contains("@vertex"));
        assert!(vs_wgsl.contains("mat4x4<f32>"));
        assert!(vs_wgsl.contains("out.position = u.uMvp * in.aPos;"));
        assert!(vs_wgsl.contains("out.vUv = in.aUv;"));

        let fs_id = gl.create_shader(ShaderStage::Fragment);
        gl.shader_source(fs_id, fs);
        let fs_wgsl = gl.compile_shader(fs_id).unwrap();
        assert!(fs_wgsl.contains("@fragment"));
        assert!(fs_wgsl.contains("textureSample(uTex, uTex_samp, in.vUv)"));

        let prog = gl.create_program();
        gl.attach_shader(prog, vs_id).unwrap();
        gl.attach_shader(prog, fs_id).unwrap();
        let combined = gl.link_program(prog).unwrap();
        assert!(combined.contains("vs_main") && combined.contains("fs_main"));
    }

    #[test]
    fn gles_clear_texture_and_draw_triangle() {
        let mut gl = GlesContext::new(64, 64);
        gl.clear_color(0.0, 0.0, 0.0, 1.0);
        gl.clear();

        let tex = gl.gen_texture();
        gl.bind_texture(Some(tex));
        gl.tex_image_2d(2, 2, &[255; 16]).unwrap();

        gl.draw_triangles(&[
            Vertex2D {
                x: -0.5,
                y: -0.5,
                color: 0xFFFF_0000,
            },
            Vertex2D {
                x: 0.5,
                y: -0.5,
                color: 0xFF00_FF00,
            },
            Vertex2D {
                x: 0.0,
                y: 0.5,
                color: 0xFF00_00FF,
            },
        ]);
        assert!(gl.framebuffer.count_pixels_not(0xFF00_0000) > 100);
        assert_eq!(gl.read_pixels_rgba().len(), 64 * 64 * 4);
    }
}
