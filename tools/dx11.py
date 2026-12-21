"""Offline conversion of the private shader set. Requires Khronos SDK tools and Windows."""

import ctypes as c
import json, shutil, re, struct, subprocess, sys
from pathlib import Path

src = Path("target/dxsrc")
dst = Path("target/dx11")
dst.mkdir(exist_ok=True)
tools = Path("target/khronos")
glslang = tools / "glslang-build/StandAlone/glslang.exe"
cross = tools / "SPIRV-Cross-build/spirv-cross.exe"
if not glslang.is_file():
    glslang = shutil.which("glslang") or shutil.which("glslangValidator")
if not cross.is_file():
    cross = shutil.which("spirv-cross")
if not glslang or not cross:
    sys.exit("Put glslang and spirv-cross on PATH")
if not any(src.glob("*.vert")):
    sys.exit("Export the collection shaders before compiling them")

fxc = c.WinDLL("d3dcompiler_47.dll").D3DCompile
ptr = c.c_void_p


def blob(b):
    table = c.cast(b, c.POINTER(c.POINTER(ptr)))[0]

    def call(i):
        return c.WINFUNCTYPE(c.c_size_t, ptr)(table[i])(b)

    data = c.string_at(call(3), call(4))
    call(2)
    return data


def compile_stage(source, stage):
    data = source.encode()
    result, error = ptr(), ptr()
    code = fxc(
        data,
        c.c_size_t(len(data)),
        None,
        None,
        None,
        b"main",
        stage.encode(),
        1 << 15,
        0,
        c.byref(result),
        c.byref(error),
    )
    log = blob(error).decode(errors="replace") if error else ""
    if code:
        raise ValueError(log)
    return blob(result)


def run(*args):
    r = subprocess.run(args, capture_output=True)
    if r.returncode:
        raise ValueError((r.stdout + r.stderr).decode(errors="replace"))
    return r.stdout.decode()


def convert(key):
    shaders = []
    # Both shader stages share one constant buffer, aligned by float4 register.
    fields = {}
    n = 0
    for ext in ["vert", "frag"]:
        file = src / (key + "." + ext)
        spv = file.with_suffix("." + ext + ".spv")
        run(
            glslang,
            "-G",
            "--auto-map-locations",
            "--auto-map-bindings",
            "-o",
            spv,
            file,
        )
        h = run(
            cross,
            spv,
            "--remove-unused-variables",
            "--hlsl",
            "--shader-model",
            "50",
            *(["--flip-vert-y"] if ext == "vert" else []),
        )
        file.with_suffix("." + ext + ".raw").write_text(h)
        shaders.append(h)
    textures = set()

    def bind(m):
        textures.add(int(m[2]))
        return m[1] + m[3] + m[2] + ")"

    def field(m):
        nonlocal n
        typ, name, count = m.groups()
        if typ == "float4x4":
            # Scene vertices already have the transform applied by the renderer.
            return (
                "static const float4x4 "
                + name
                + " = float4x4(1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1);"
            )
        if typ not in ("float", "float2", "float3", "float4", "int", "bool"):
            raise ValueError(typ)
        if name not in fields:
            fields[name] = (n, int(count or 1), typ)
            n += int(count or 1)
        return ""

    def rewrite(h):
        h = re.sub(
            r"(^[^\n]*?\bg_Texture(\d+)(?:_sampler)?\s*:\s*register\()([st])\d+\)",
            bind,
            h,
            flags=re.M,
        )
        h = re.sub(
            r"(^SamplerState _g_Texture(\d+)_sampler\s*:\s*register\()([s])\d+\)",
            bind,
            h,
            flags=re.M,
        )
        return re.sub(r"uniform (\w+) (\w+)(?:\[(\d+)\])?;", field, h)

    v, f = map(rewrite, shaders)
    head = "cbuffer SceneParams : register(b0) {\n"
    for name, (i, size, ty) in fields.items():
        head += (
            f"{ty} {name}"
            + (f"[{size}]" if size > 1 else "")
            + f" : packoffset(c{i});\n"
        )
    head = head + "};\n" if fields else ""
    inputs = {"a_Position": 0, "a_TexCoord": 1, "a_SpriteTint": 2}
    v = re.sub(
        r"\b(a_\w+) : TEXCOORD\d+",
        lambda m: m[1] + " : TEXCOORD" + str(inputs[m[1]]),
        v,
    )
    # D3D links varying registers by position. Keep the same declaration
    # order even if a pixel shader uses only a subset of the vertex outputs.
    vary = re.search(r"struct SPIRV_Cross_Output\s*\{(.*?)\};", v, re.S)[1]
    vary = re.sub(r"float4 gl_Position : SV_Position;", "", vary)

    def link(m):
        extra = "".join(line + "\n" for line in m[1].splitlines() if "SV_" in line)
        return "struct SPIRV_Cross_Input {\n" + vary + extra + "};"

    f = re.sub(r"struct SPIRV_Cross_Input\s*\{(.*?)\};", link, f, flags=re.S)
    # The original linker eliminates declarations unused by this combo.
    for name in re.findall(r"(\w+) = stage_input\.\1;", f):
        if name not in vary and f.count(name) == 3:
            f = f.replace(f"{name} = stage_input.{name};", "")
    # One mip only. Dynamic loops cannot use implicit derivatives in SM5.
    if "for (" in f or "while (" in f:
        offset = 0
        while (i := f.find(".Sample(", offset)) >= 0:
            j = i + 8
            depth = 1
            while depth:
                depth += (f[j] == "(") - (f[j] == ")")
                j += 1
            f = f[:i] + ".SampleLevel(" + f[i + 8 : j - 1] + ",0.0)" + f[j:]
            offset = i + 13
    a, b = [
        compile_stage(head + source, stage)
        for source, stage in ((v, "vs_5_0"), (f, "ps_5_0"))
    ]
    metadata = json.dumps([fields, sorted(textures), "a_SpriteTint" in v]).encode()
    (dst / (key + ".bin")).write_bytes(
        struct.pack("<II", len(metadata), len(a)) + metadata + a + b
    )


if __name__ == "__main__":
    failed = 0
    print("Compiling", len(list(src.glob("*.vert"))), "shader pairs")
    for p in sorted(src.glob("*.vert")):
        try:
            convert(p.stem)
        except Exception as e:
            failed += 1
            print(p.stem, e, flush=True)
    sys.exit(bool(failed))
