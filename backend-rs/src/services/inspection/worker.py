import base64
import csv
import io
import json
import re
import resource
import shutil
import subprocess
import sys
import zipfile
from decimal import Decimal
from html import escape
from html.parser import HTMLParser
from pathlib import Path
from xml.etree import ElementTree as ET

FMT = sys.argv[1]
SOURCE = Path("source." + FMT)
LIMIT = 5000
output = {"findings": [], "tables": [], "pages": [], "html": None, "text": None}

class Problem(Exception):
    pass

def ensure(test, message="格式检查中断，请核对原件"):
    if not test:
        raise Problem(message)

def note(message):
    if len(output["findings"]) < 20 and message not in output["findings"]:
        output["findings"].append(message)

def limits():
    resource.setrlimit(resource.RLIMIT_CPU, (30, 32))
    resource.setrlimit(resource.RLIMIT_FSIZE, (64 << 20, 64 << 20))
    if sys.platform.startswith("linux"):
        resource.setrlimit(resource.RLIMIT_AS, (1536 << 20, 1536 << 20))
        import ctypes as c

        class Arg(c.Structure):
            _fields_ = [("arg", c.c_uint), ("op", c.c_int),
                        ("a", c.c_uint64), ("b", c.c_uint64)]
        lib = c.CDLL("libseccomp.so.2")
        lib.seccomp_init.restype = c.c_void_p
        ctx = c.c_void_p(lib.seccomp_init(0x7fff0000))
        ensure(ctx.value)
        for name in [b"socket", b"socketpair"]:
            number = lib.seccomp_syscall_resolve_name(name)
            ensure(number >= 0)
            ensure(lib.seccomp_rule_add_array(ctx, 0x50001, number, 1, c.byref(Arg(0, 1, 1, 0))) == 0)
        ensure(lib.seccomp_load(ctx) == 0)
        lib.seccomp_release(ctx)
    elif sys.platform != "darwin":
        raise Problem("请在已配置隔离渲染的服务上预览")

def text_source():
    raw = SOURCE.read_bytes()
    ensure(len(raw) <= 4 << 20, "文本超过 4 MB，请分段核对")
    encoding = "utf-16" if raw[:2] in [b"\xff\xfe", b"\xfe\xff"] else "utf-8-sig"
    text = raw.decode(encoding)
    ensure(text.strip() and "\x00" not in text, "请核对文件字符编码与内容")
    if "\ufffd" in text:
        note("发现替代字符，请核对编码")
    return text

number = re.compile(r"[+-]?(?:\d{1,64})(?:\.\d{1,18})?$")

def cell_type(s):
    if not s:
        return ""
    if re.fullmatch(r"\d{4}-\d\d-\d\d", s):
        return "日期"
    if s.lower() in ["true", "false"]:
        return "布尔"
    if number.fullmatch(s) and not re.match(r"^0\d", s):
        return "数值"
    return "文本"

def table(name, rows, formulas=0):
    ensure(rows and rows[0] and 0 < len(rows[0]) <= 80, "请核对表头，预览支持 80 列")
    ensure(len(rows) <= LIMIT+1, "表格超过 5000 行，请分表核对")
    width = len(rows[0])
    ensure(all(len(row) == width for row in rows), "列数有变化，请核对表格结构")
    ensure(sum(len(x) for row in rows for x in row) <= 2_000_000, "表格内容超过预览范围")
    if len(set(rows[0])) != width or any(not v.strip() for v in rows[0]):
        note("请核对重名或空白表头")
    if any(x.lstrip().startswith(("=", "@", "+", "-")) and not number.fullmatch(x)
           for row in rows for x in row):
        note("公式样式内容按原文显示")
    data = rows[1:]
    total_row = data.pop() if data and data[-1][0].strip().casefold() in ("合计", "总计", "total") else None
    types, totals = [], []
    for i in range(width):
        values = [r[i] for r in data if r[i].strip()]
        kinds = set(map(cell_type, values))
        types.append("混合" if len(kinds)>1 else next(iter(kinds), "空"))
        if len(kinds) > 1:
            note(f"第 {i+1} 列含多种类型")
        total = ""
        if kinds == {"数值"}:
            total = str(sum(Decimal(x) for x in values))
            if total_row and i and total_row[i] and (not number.fullmatch(total_row[i])
                                                     or Decimal(total_row[i]) != Decimal(total)):
                note(f"第 {i+1} 列合计待核对")
        totals.append(total)
    if not data:
        note("请核对表格数据行")
    output["tables"].append({"name": name, "count": len(data), "rows": rows[:101],
                             "types": types, "totals": totals, "formulas": formulas})

def csv_check():
    items = []
    for row in csv.reader(io.StringIO(text_source(), newline=""), strict=True):
        if row:
            items.append(row)
        ensure(len(items) <= LIMIT+1, "表格超过 5000 行，请分表核对")
    table("CSV", items)

def validate_zip(archive):
    members = archive.infolist()
    ensure(len(members) <= 1600 and sum(m.file_size for m in members) <= 48 << 20, "文档展开后超过预览范围")
    ensure(len(set(archive.namelist())) == len(members))
    for m in members:
        name = m.filename.lower()
        ensure(not (name.startswith(("/", ".")) or ".." in name or "\\" in name
                    or m.flag_bits & 1 or m.file_size > 16 << 20))
        if re.fullmatch(r"(?:ppt|xl|word)/printersettings/printersettings\d+\.bin",name):
            ensure(m.file_size<=65536)
            continue
        ensure(not any(k in name for k in ("vbaproject", "/embeddings/", "activex", "/externallinks/",
                                          ".ole", ".bin", ".wmf", ".emf", ".svg")),
               "文档含嵌入资源，请核对原件")
        if name.endswith((".xml", ".rels")):
            raw = archive.read(m)
            ensure(b"<!DOCTYPE" not in raw.upper() and b"<!ENTITY" not in raw.upper() and b"\0" not in raw)
            if name.endswith(".rels"):
                for rel in ET.fromstring(raw):
                    dst = rel.get("Target", "")
                    if rel.get("TargetMode", "").lower() == "external" or re.match(r"(?i)^(?:[a-z]+:|//|\\\\)", dst):
                        ensure(rel.get("Type", "").endswith("/hyperlink")
                               and dst.startswith(("https://", "http://", "mailto:")), "文档引用了外部资源，请核对原件")
            else:
                ensure(not re.search(br"(?i)DDEAUTO|INCLUDEPICTURE|INCLUDETEXT|<w:object\b|w:attachedTemplate",raw),
                       "文档含动态引用，请核对原件")

def xml(z, path):
    return ET.fromstring(z.read(path))

def col(s):
    n = 0
    for ch in s:
        n = n*26 + ord(ch)-64
    return n-1

def xlsx_check(z):
    names = [it.attrib["name"] for it in xml(z, "xl/workbook.xml").findall(".//{*}sheet")]
    paths = sorted([p for p in z.namelist() if re.fullmatch(r"xl/worksheets/sheet\d+\.xml",p)],
                   key=lambda p: int(re.search(r"(\d+)\.xml$",p).group(1)))
    ensure(1 <= len(paths) <= 12 and len(paths)==len(names), "请核对工作表，预览支持 12 张表")
    shared = []
    if "xl/sharedStrings.xml" in z.namelist():
        shared = ["".join(t.text or "" for t in x.findall(".//{*}t")) for x in xml(z,"xl/sharedStrings.xml")]
    for name, path in zip(names,paths):
        grid, sums = {}, []
        width = height = formulas = char_count = 0
        for cell in xml(z,path).findall(".//{*}sheetData/{*}row/{*}c"):
            addr = cell.attrib["r"]
            a = re.fullmatch(r"([A-Z]{1,3})([1-9]\d{0,6})", addr)
            ensure(a)
            i,j = int(a[2]), col(a[1])
            ensure(i <= LIMIT+1 and j<80, "工作表超过 5000 行或 80 列")
            width,height=max(width,j+1),max(height,i)
            kind = cell.get("t","n")
            value = cell.findtext("{*}v","")
            if kind=="inlineStr":
                value = "".join(t.text or "" for t in cell.findall(".//{*}t"))
            elif kind=="s":
                ensure(0<=int(value)<len(shared))
                value=shared[int(value)]
            elif kind=="b":
                value="true" if value=="1" else "false"
            elif kind=="e":
                note(f"{name} {addr} 含错误值")
            expr = cell.find("{*}f")
            if expr is not None:
                formulas+=1
                match=re.fullmatch(r"(?i)SUM\(\$?([A-Z]{1,3})\$?(\d{1,5}):\$?\1\$?(\d{1,5})\)",expr.text or "")
                if not value:
                    note(f"{name} {addr} 待重新计算")
                    value="="+(expr.text or "")
                elif match and number.fullmatch(value):
                    sums.append((addr,match,value))
                else:
                    note(f"{name} 公式按已缓存结果显示，请核对计算")
            char_count+=len(value)
            ensure(char_count<=2_000_000 and len(grid)<120000 and formulas<=2000,"表格内容超过预览范围")
            grid[(i,j)]=value
        for addr,m,value in sums:
            c,start,end=col(m[1]),int(m[2]),int(m[3])
            ensure(1<=start<=end<=height and c<width)
            nums=[grid.get((i,c),"") for i in range(start,end+1)]
            if any(x and not number.fullmatch(x) for x in nums) or sum(Decimal(x or '0') for x in nums)!=Decimal(value):
                note(f"{name} {addr} 公式合计待核对")
        table(name,[[grid.get((i,j),"") for j in range(width)] for i in range(1,height+1)],formulas)

class ReportHTML(HTMLParser):
    allowed=set("h1 h2 h3 h4 h5 h6 section article header main footer div p b i em strong pre code br hr ul ol li details summary table thead tbody tr th td tfoot caption span small mark figure figcaption meter progress svg g title desc rect text line path circle polyline polygon".split())
    attrs=set("width height viewbox x y x1 y1 x2 y2 cx cy r rx ry fill stroke d points stroke-width font-size min max value colspan rowspan".split())
    blocked=set("script style noscript iframe template object canvas video audio".split())
    def __init__(self):
        super().__init__()
        self.parts=[]
        self.hidden=[]
        self.visible=0

    def handle_starttag(self, tag, attrs):
        if tag in self.blocked:
            self.hidden.append(tag)
            note("已提取静态内容与可展开图表")
        if self.hidden or tag not in self.allowed:
            if tag in {"img","link","base","form","embed"}:
                note("外部资源已隔离")
            return
        self.parts.append("<"+tag)
        for k,v in attrs:
            if k=="open" and tag=="details":
                self.parts.append(" open")
            elif k in self.attrs and v and len(v)<20000 and re.fullmatch(r"[-+#.%a-zA-Z0-9, \t]+",v):
                self.parts.append(f' {"viewBox" if k=="viewbox" else k}="{escape(v,quote=True)}"')
            elif k.startswith("on") or k in {"href","src"}:
                note("外部资源已隔离")
        self.parts.append(">")

    def handle_endtag(self, tag):
        if self.hidden and tag==self.hidden[-1]:
            self.hidden.pop()
        elif not self.hidden and tag in self.allowed:
            self.parts.append("</"+tag+">")

    def handle_data(self, text):
        if not self.hidden:
            self.visible+=len(text.strip())
            self.parts.append(escape(text))

def html_check():
    parser=ReportHTML()
    parser.feed(text_source())
    parser.close()
    ensure(parser.visible and len(parser.parts)<60000, "请核对 HTML 报告的可见内容")
    output["html"]="".join(parser.parts)

def call(command,seconds=18):
    result=subprocess.run(command,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,check=True,timeout=seconds)
    return result.stdout

def shapes(z):
    size=xml(z,"ppt/presentation.xml").find(".//{*}sldSz")
    w,h=int(size.attrib['cx']),int(size.attrib['cy'])
    slides=[n for n in z.namelist() if re.fullmatch(r"ppt/slides/slide\d+\.xml",n)]
    ensure(1<=len(slides)<=24, "预览支持 24 页")
    pages={}
    for num,path in enumerate(sorted(slides,key=lambda n:int(re.search(r"(\d+)\.xml$",n).group(1))),1):
        texts,problems=[],[]
        for shape in xml(z,path).findall(".//{*}sp"):
            label="".join(t.text or "" for t in shape.findall(".//{*}t"))
            texts.append(label)
            off=shape.find(".//{*}xfrm/{*}off")
            ext=shape.find(".//{*}xfrm/{*}ext")
            if label and off is not None and ext is not None:
                x,y=int(off.get("x")),int(off.get("y"))
                if x<0 or y<0 or x+int(ext.get("cx"))>w or y+int(ext.get("cy"))>h:
                    problems.append("文本框超出页面边界")
        pages[num]=(texts,problems)
    return pages

def ocr(image):
    if sys.argv[2]!="ocr" or not shutil.which("tesseract"):
        return "",None
    try:
        rows=call(["tesseract",str(image),"stdout","-l","chi_sim+eng","tsv"],8).decode("utf8").splitlines()
        parts=[r.split("\t",11) for r in rows[1:]]
        words=[(x[11].strip(),float(x[10])) for x in parts if len(x)>11 and x[11].strip() and float(x[10])>=0]
        if words:
            return " ".join(k for k,_ in words)[:4000],round(sum(p for _,p in words)/len(words),1)
    except (OSError,ValueError,subprocess.SubprocessError):
        pass
    return "",None

def pages(pdf,source_info):
    from PIL import Image, ImageChops
    from pdfminer.high_level import extract_pages
    from pdfminer.layout import LTTextContainer, LTChar

    def chars(node):
        for item in node:
            if isinstance(item, LTChar):
                yield item
            elif hasattr(item,"__iter__"):
                yield from chars(item)

    def flat(text):
        return re.sub(r"\s+","",text)

    info=call(["pdfinfo",str(pdf)]).decode("utf8",errors="replace")
    match=re.search(r"(?m)^Pages:\s+(\d+)",info)
    ensure(match and 1<=int(match[1])<=24,"预览支持 1 至 24 页")
    amount=int(match[1])
    if source_info and len(source_info)!=amount:
        note("导出页数有变化，请核对分页")
    call(["pdftoppm","-png","-scale-to","1200","-f","1","-l",str(amount),str(pdf),"page"])
    images=sorted(Path.cwd().glob("page-*.png"),key=lambda p:int(p.stem.split("-")[1]))
    ensure(len(images)==amount,"请核对渲染页数")
    total=0
    for i,layout in enumerate(extract_pages(pdf,maxpages=amount),1):
        expected,issues=source_info.get(i,([],[]))
        text="\n".join(item.get_text() for item in layout if isinstance(item,LTTextContainer)).strip()
        if any(ch.x0< -1 or ch.y0< -1 or ch.x1>layout.width+1 or ch.y1>layout.height+1 for ch in chars(layout)):
            issues.append("文字超出页面边界")
        if any(k in text for k in ["\ufffd","(cid:","\u25a1","\x00"]):
            issues.append("存在待核对字形")
        if any(flat(line) and flat(line) not in flat(text) for line in expected):
            issues.append("原稿文字与渲染结果有差异，请核对截断或缺字")
        raster=images[i-1]
        with Image.open(raster) as raw:
            image=raw.convert("RGB")
            region=ImageChops.difference(image,Image.new("RGB",image.size,"white")).getbbox()
            if not region:
                issues.append("空白页")
            frame=io.BytesIO()
            image.save(frame,"JPEG",quality=88)
        confidence=None
        if not text and region:
            text,confidence=ocr(raster)
            if confidence is None:
                issues.append("扫描页，需要 OCR 识别")
            else:
                issues.append("OCR 低置信度，请核对文字" if confidence<85 else "已提取 OCR 文字，请核对原图")
        image=base64.b64encode(frame.getvalue()).decode("ascii")
        total+=len(image)
        ensure(total<11<<20,"渲染结果超过预览范围，请分段检查")
        output["pages"].append({"number":i, "text":text[:4000],"image":image,
                                "findings":list(dict.fromkeys(issues)),"ocr_confidence":confidence})
    ensure(len(output["pages"])==amount,"请核对 PDF 页数")

def office():
    with zipfile.ZipFile(SOURCE) as z:
        validate_zip(z)
        if FMT=="xlsx":
            xlsx_check(z)
            return
        source_info=shapes(z) if FMT=="pptx" else {}
        paragraphs=[]
        if FMT=="docx":
            doc=xml(z,"word/document.xml")
            paragraphs=["".join(t.text or "" for t in para.findall(".//{*}t")) for para in doc.findall(".//{*}p")]
    profile=Path.cwd()/"profile"
    (profile/"user").mkdir(parents=True)
    (profile/"user/registrymodifications.xcu").write_text(
        '<?xml version="1.0"?><oor:items xmlns:oor="http://openoffice.org/2001/registry">'
        '<item oor:path="/org.openoffice.Office.Common/Security/Scripting">'
        '<prop oor:name="MacroSecurityLevel" oor:op="fuse"><value>3</value></prop></item></oor:items>')
    call(["soffice","-env:UserInstallation="+profile.as_uri(),"--headless","--norestore","--nodefault",
          "--nolockcheck","--convert-to","pdf","--outdir",str(Path.cwd()),str(SOURCE)],25)
    pages(Path("source.pdf"),source_info)
    if paragraphs:
        rendered=re.sub(r"\s+", "", "".join(p["text"] for p in output["pages"]))
        if any(re.sub(r"\s+","",para) not in rendered for para in paragraphs if para.strip()):
            note("文字覆盖待核对，请检查分页、缺字或截断")

try:
    limits()
    if FMT=="csv":
        csv_check()
    elif FMT=="md":
        text=text_source()
        ensure(len(text)<=200000,"Markdown 超过 20 万字，请分段检查")
        if len(re.findall(r"(?m)^\s*```",text))%2:
            note("请核对代码块的结束标记")
        output["text"]=text
    elif FMT in ("html","htm"):
        html_check()
    elif FMT=="pdf":
        pages(SOURCE,{})
    elif FMT in ("docx","pptx","xlsx"):
        office()
except Problem as exc:
    note(str(exc))
except (ImportError,FileNotFoundError):
    note("请配置文档渲染工具，原件可下载")
except (UnicodeError,csv.Error):
    note("请核对文本编码和引号")
except Exception:
    note("内容解析中断，请核对原件或重新生成")
Path("check.json").write_text(json.dumps(output,ensure_ascii=False,allow_nan=False),encoding="utf-8")
