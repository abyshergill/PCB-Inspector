//! Native MCP server for AI-assisted template setup (no Python required).
//!
//! Build: cargo build --release --example pcb_mcp
//! Set PCB_INSPECTOR_HOME to the same absolute directory as the application.
//! Commands: init | serve | approve DRAFT_ID. See AI_SETUP.md.
use anyhow::{bail, ensure, Context, Result};
use image::{Rgb, RgbImage};
use imageproc::{drawing::{draw_hollow_rect_mut, draw_hollow_ellipse_mut}, rect::Rect};
use pcb_inspector::{config, models::{MasterTemplate,ComponentAnnotation,CodeRegionAnnotation}};
use serde_json::{json, Value};
use std::{collections::HashSet, fs, io::{self, BufRead, Write}, path::{Path,PathBuf}};
use uuid::Uuid;

/// Setup questions the AI host must ask the operator before drafting
/// (kept identical to the Python edition's pcb_setup.QUESTIONS).
const QUESTIONS: [&str; 5] = [
    "Is this a known-good board captured in the inspection fixture?",
    "What are the product, revision and board side?",
    "Which components must be inspected and which regions ignored?",
    "Which serial code region and type, if any?",
    "What module and component limits should be trialled? These need qualification.",
];
const INSTRUCTIONS: &str = "Only view photos the operator authorizes. Ask the view_board questions before drafting. Never infer qualification.";

fn folder(name: &str) -> Result<PathBuf> {
    let dir = config::base_dir().join(name);
    ensure!(!dir.is_symlink(), "Use a regular station directory");
    fs::create_dir_all(&dir)?;
    Ok(std::path::absolute(dir)?)
}
fn safe_photo(s: &str) -> bool {
    let n = s.to_ascii_lowercase();
    s.len() <= 125 && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_- .".contains(&b))
        && [".jpg", ".jpeg", ".png"].iter().any(|ext| n.ends_with(*ext))
}
fn load(path: &Path, max: u64) -> Result<RgbImage> {
    ensure!(path.is_file() && !path.is_symlink() && path.metadata()?.len() <= max, "Missing, linked or oversized image");
    let data = fs::read(path)?;
    let format = image::guess_format(&data)?;
    ensure!(matches!(format,image::ImageFormat::Png | image::ImageFormat::Jpeg), "Use PNG/JPEG");
    let (w,h) = image::ImageReader::with_format(io::Cursor::new(&data),format).into_dimensions()?;
    ensure!(w.max(h) <= 12000 && u64::from(w)*u64::from(h) <= 25_000_000, "Image too large");
    let decoded = image::load_from_memory_with_format(&data, format)?;
    ensure!(matches!(decoded.color(), image::ColorType::L8 | image::ColorType::Rgb8), "Use 8-bit RGB or grayscale");
    Ok(decoded.to_rgb8())
}
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3)*4);
    for c in bytes.chunks(3) {
        let n = u32::from(c[0])<<16 | u32::from(*c.get(1).unwrap_or(&0))<<8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4usize {
            out.push(if i > c.len() { '=' } else { TABLE[((n >> (18-6*i)) & 63) as usize] as char });
        }
    }
    out
}
fn response(text: Value, image: Option<&RgbImage>) -> Result<Value> {
    let mut content = vec![json!({"type":"text", "text":text.to_string()})];
    if let Some(im) = image {
        let mut bytes = vec![];
        let thumb = image::DynamicImage::ImageRgb8(im.clone()).thumbnail(1536,1536).to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes,92).encode_image(&thumb)?;
        content.push(json!({"type":"image","mimeType":"image/jpeg","data":base64(&bytes)}));
    }
    Ok(json!({"content":content,"isError":false}))
}
fn text<'a>(item: &'a Value, key: &str) -> Result<&'a str> {
    item[key].as_str().with_context(|| format!("Missing string: {key}"))
}
fn threshold(v: &Value) -> Result<f64> {
    let n = v.as_f64().context("Numeric threshold required")?;
    ensure!(n > 0.0 && n <= 100.0,"Threshold outside (0,100]");
    Ok(n)
}
fn region(item: &Value, im: &RgbImage) -> Result<(i32,i32,i32,i32)> {
    let b = item["box"].as_array().context("Expected box")?;
    ensure!(b.len()==4,"Supply 4 coordinates");
    let mut a = [0i32;4];
    for (i,v) in b.iter().enumerate() {
        a[i] = v.as_u64().filter(|n| *n <= 1000).context("Use integer coordinates 0..1000")? as i32;
    }
    let [l,t,r,b] = a;
    let (iw,ih) = (im.width() as i32,im.height() as i32);
    let (x,y) = (l*iw/1000,t*ih/1000);
    let (w,h) = ((r*iw+999)/1000-x,(b*ih+999)/1000-y);
    ensure!(l<r && t<b && w>=3 && h>=3,"Invalid or too small area");
    Ok((x,y,w,h))
}
fn recipe(s: &Value, im: &RgbImage) -> Result<MasterTemplate> {
    let name = text(s,"name")?;
    let upper = name.to_ascii_uppercase();
    ensure!(!name.is_empty() && name.len()<=64 && name.as_bytes()[0].is_ascii_alphanumeric()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        && !matches!(upper.as_str(),"CON"|"AUX"|"PRN"|"NUL")
        && !(upper.len()==4 && (upper.starts_with("COM") || upper.starts_with("LPT")) && upper.as_bytes()[3].is_ascii_digit()), "Invalid recipe name");
    let mut t = MasterTemplate::new(name,"",threshold(&s["module_threshold"])?);
    let rows = s["components"].as_array().context("Missing components")?;
    let codes = s["codes"].as_array().context("Supply codes array or []")?;
    ensure!((1..=200).contains(&rows.len()) && codes.len()<=16,"Need 1-200 components and 0-16 codes");
    let mut seen=HashSet::new();
    for row in rows {
        let label = text(row,"name")?;
        ensure!(!label.is_empty() && label.len()<=48 && label.as_bytes()[0].is_ascii_alphanumeric()
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || b"_- .".contains(&b))
            && seen.insert(label.to_ascii_lowercase()),"Invalid or duplicate reference");
        let (x,y,w,h) = region(row,im)?;
        let mut c = ComponentAnnotation::new(label,x,y,w,h);
        c.shape = text(row,"shape")?.to_owned();
        ensure!(matches!(c.shape.as_str(),"rect"|"circle"),"Invalid shape");
        c.similarity_threshold = threshold(&row["threshold"])?;
        t.components.push(c);
    }
    for row in codes {
        let kind = text(row,"type")?;
        ensure!(matches!(kind,"QR"|"Barcode"|"Auto"|"OCR"),"Invalid code type");
        let (x,y,w,h) = region(row,im)?;
        t.code_regions.push(CodeRegionAnnotation::new(kind,x,y,w,h));
    }
    Ok(t)
}
fn overlay(mut im: RgbImage, t: &MasterTemplate) -> Result<RgbImage> {
    use ab_glyph::FontRef;
    use imageproc::drawing::draw_text_mut;
    let font=FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).map_err(|_| anyhow::anyhow!("Font missing"))?;
    let mut draw = |name:&str,x:i32,y:i32,w:i32,h:i32,circle:bool,color:Rgb<u8>| {
        if circle { draw_hollow_ellipse_mut(&mut im,(x+w/2,y+h/2),w/2,h/2,color); }
        else { draw_hollow_rect_mut(&mut im,Rect::at(x,y).of_size(w as u32,h as u32),color); }
        draw_text_mut(&mut im,color,x,(y-17).max(0),16.0f32,&font,name);
    };
    for c in &t.components { draw(&c.name,c.x,c.y,c.w,c.h,c.shape=="circle",Rgb([0,255,255])); }
    for c in &t.code_regions { draw(&c.code_type,c.x,c.y,c.w,c.h,false,Rgb([255,165,0])); }
    Ok(im)
}
fn call(name:&str,s:&Value) -> Result<Value> {
    let dir=folder("ai_inbox")?;
    if name=="list_boards" {
        let mut names=vec![];
        for e in fs::read_dir(dir)? {
            let e=e?;
            let n=e.file_name().to_string_lossy().into_owned();
            if e.file_type()?.is_file() && safe_photo(&n) { names.push(n); }
        }
        names.sort();
        return response(json!({"images":names}),None);
    }
    let filename=text(s,"image")?;
    ensure!(safe_photo(filename),"Use a PNG/JPEG filename in ai_inbox");
    let im=load(&dir.join(filename),24*1024*1024)?;
    if name=="view_board" {
        return response(json!({"size":im.dimensions(),"questions":QUESTIONS}),Some(&im));
    }
    ensure!(name=="draft_setup" && s["known_good"]==true,"Operator must confirm known-good photo");
    let t=recipe(s,&im)?;
    let id=Uuid::new_v4().simple().to_string();
    let dest=folder("ai_drafts")?.join(&id);
    fs::create_dir(&dest)?;
    im.save(dest.join("golden.png"))?;
    let view=overlay(im,&t)?;
    view.save(dest.join("preview.png"))?;
    fs::write(dest.join("proposal.json"),serde_json::to_vec_pretty(s)?)?;
    response(json!({"draft":id,"template":t.template_name,"review":dest.join("preview.png"),"next":"Review locally. Not published."}),Some(&view))
}
fn publish(path:&Path,data:&[u8]) -> Result<()> {
    let tmp=path.with_file_name(format!(".{}.tmp",Uuid::new_v4()));
    let mut file=fs::File::create_new(&tmp)?;
    let result=(|| -> io::Result<()> {
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::hard_link(&tmp,path)
    })();
    let _=fs::remove_file(tmp);
    result?;
    Ok(())
}
fn approve(id:&str) -> Result<PathBuf> {
    approve_with(id, || { let mut a=String::new(); io::stdin().read_line(&mut a)?; Ok(a) })
}
/// Publishes a reviewed draft once `confirm` returns the exact template name.
fn approve_with(id:&str, confirm:impl FnOnce() -> io::Result<String>) -> Result<PathBuf> {
    ensure!(id.len()==32 && id.bytes().all(|c|c.is_ascii_hexdigit()),"Invalid draft ID");
    let dir=folder("ai_drafts")?.join(id);
    ensure!(!dir.is_symlink(),"Linked draft");
    let spec:Value=serde_json::from_slice(&fs::read(dir.join("proposal.json"))?)?;
    let im=load(&dir.join("golden.png"),100*1024*1024)?;
    let mut t=recipe(&spec,&im)?;
    overlay(im.clone(),&t)?.save(dir.join("preview.png"))?;
    println!("Review {} and confirm known-good reference.\n{spec:#}\nType {} to publish:",dir.join("preview.png").display(),t.template_name);
    let answer=confirm()?;
    ensure!(answer.trim()==t.template_name,"Cancelled");
    let golden=folder("golden_images")?.join(format!("{}_{id}.png",t.template_name));
    let target=folder("templates")?.join(format!("{}.json",t.template_name));
    t.golden_image_path=golden.to_str().context("Non-UTF8 path")?.to_owned();
    let data=serde_json::to_vec_pretty(&t)?;
    let mut png=io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(im).write_to(&mut png,image::ImageFormat::Png)?;
    publish(&golden,png.get_ref())?;
    if let Err(e)=publish(&target,&data) { let _=fs::remove_file(golden);return Err(e); }
    println!("Published {}. Qualify before production.",target.display());
    Ok(target)
}
fn rpc(req:Value, tools:&Value) -> Option<Value> {
    if req["jsonrpc"]!="2.0" || !req["method"].is_string() {
        return Some(json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Invalid Request"}}));
    }
    let id=req.get("id")?;
    let p=&req["params"];
    let result=match req["method"].as_str().unwrap_or("") {
        "initialize"=>{
            let version=match p["protocolVersion"].as_str() {
                Some(v @ ("2024-11-05"|"2025-03-26"|"2025-06-18"|"2025-11-25"))=>v,
                _=>"2025-11-25",
            };
            json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"pcb-inspector-rust","version":"1.0.0"},"instructions":INSTRUCTIONS})
        },
        "ping"=>json!({}),
        "tools/list"=>json!({"tools":tools}),
        "tools/call"=>{
            let n=p["name"].as_str().unwrap_or("");
            if !matches!(n,"list_boards"|"view_board"|"draft_setup") {
                return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"Unknown tool"}}));
            }
            call(n,&p["arguments"]).unwrap_or_else(|e|json!({"isError":true,"content":[{"type":"text","text":e.to_string()}]}))
        },
        _=>return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}})),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
fn main() -> Result<()> {
    let args:Vec<_>=std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("serve")=>{
            let tools:Value=serde_json::from_str(include_str!("../pcb_tools.json"))?;
            for line in io::stdin().lock().lines() {
                let reply=match serde_json::from_str(&line?) {
                    Ok(req)=>rpc(req,&tools),
                    Err(_)=>Some(json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}})),
                };
                if let Some(v)=reply {println!("{v}");io::stdout().flush()?;}
            }
        },
        Some("init")=>{
            folder("ai_inbox")?;
            println!("{:#}",json!({"mcpServers":{"pcb-inspector":{"command":std::env::current_exe()?,"args":["serve"],"env":{"PCB_INSPECTOR_HOME":std::path::absolute(config::base_dir())?}}}}));
        },
        Some("approve")=>{ approve(args.get(2).context("Supply draft ID")?)?; },
        _=>bail!("Use init | serve | approve DRAFT_ID"),
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transport() {
        assert_eq!(base64(b"M"),"TQ==");
        assert_eq!(base64(b"Ma"),"TWE=");
        assert_eq!(base64(b"Man"),"TWFu");
        assert!(!safe_photo("../a.png"));
        assert!(rpc(json!({"jsonrpc":"2.0","method":"notifications/initialized"}),&Value::Null).is_none());
        assert_eq!(rpc(json!([1]),&Value::Null).unwrap()["error"]["code"],-32600);
    }
    #[test]
    fn scale() {
        let im=RgbImage::new(320,200);
        assert_eq!(region(&json!({"box":[100,100,300,400]}),&im).unwrap(),(32,20,64,60));
        assert!(region(&json!({"box":[1,2,1100,450]}),&im).is_err());
    }
    /// Draft -> approve -> the desktop app's template manager loads it.
    /// The only test touching PCB_INSPECTOR_HOME, so no cross-test races.
    #[test]
    fn draft_approve_and_load() {
        let home=tempfile::tempdir().unwrap();
        std::env::set_var("PCB_INSPECTOR_HOME",home.path());
        let mut im=RgbImage::from_pixel(320,200,Rgb([0,128,0]));
        for x in 32..96 { for y in 20..80 { im.put_pixel(x,y,Rgb([255,255,255])); } }
        im.save(folder("ai_inbox").unwrap().join("good.png")).unwrap();
        let tools:Value=serde_json::from_str(include_str!("../pcb_tools.json")).unwrap();
        let listed=rpc(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),&tools).unwrap();
        assert_eq!(listed["result"]["tools"].as_array().unwrap().len(),3);
        let spec=json!({"name":"A_R1_TOP","image":"good.png","known_good":true,"module_threshold":90,
            "components":[{"name":"U1","threshold":95,"shape":"rect","box":[100,100,300,400]}],
            "codes":[{"type":"QR","box":[500,500,800,800]}]});
        assert!(call("draft_setup",&json!({"known_good":false,"image":"good.png"})).is_err());
        let draft=call("draft_setup",&spec).unwrap();
        assert_eq!(draft["content"][1]["type"],"image");
        let info:Value=serde_json::from_str(draft["content"][0]["text"].as_str().unwrap()).unwrap();
        let id=info["draft"].as_str().unwrap();
        assert!(approve_with(id,|| Ok("wrong".into())).is_err());
        assert!(!home.path().join("templates").join("A_R1_TOP.json").exists());
        approve_with(id,|| Ok("A_R1_TOP\n".into())).unwrap();
        let mgr=pcb_inspector::template_manager::MasterTemplateManager::new(None).unwrap();
        let t=mgr.load("A_R1_TOP").unwrap();
        assert_eq!((t.components[0].x,t.components[0].w),(32,64));
        assert_eq!(t.code_regions[0].code_type,"QR");
        assert!(Path::new(&t.golden_image_path).exists());
        // A second approval must never overwrite the published template.
        let again=call("draft_setup",&spec).unwrap();
        let info:Value=serde_json::from_str(again["content"][0]["text"].as_str().unwrap()).unwrap();
        assert!(approve_with(info["draft"].as_str().unwrap(),|| Ok("A_R1_TOP".into())).is_err());
    }
}
