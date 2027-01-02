// Shrinks a captured picture on the graphics card that holds it, so only the small one is
// read back into memory. What fails here is no error: the caller reads the whole picture
// and shrinks it on the CPU.

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_READ, D3D11_FILTER_MIN_MAG_MIP_LINEAR,
    D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SAMPLER_DESC, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, D3D11_VIEWPORT, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView, ID3D11SamplerState,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::core::{Error, PCSTR, s};

use super::pack_rows;

/// One triangle over the whole target. Each new pixel is the average of four bilinear
/// samples a quarter of it away from its middle: smooth up to a quarter of the size.
const SHADER: &str = "
Texture2D picture : register(t0);
SamplerState smooth : register(s0);
void vs(uint id : SV_VertexID, out float4 at : SV_Position, out float2 uv : TEXCOORD0) {
    uv = float2((id << 1) & 2, id & 2);
    at = float4(uv.x * 2 - 1, 1 - uv.y * 2, 0, 1);
}
float4 ps(float4 at : SV_Position, float2 uv : TEXCOORD0) : SV_Target {
    float2 d = float2(ddx(uv.x), ddy(uv.y)) * 0.25;
    return (picture.Sample(smooth, uv - d) + picture.Sample(smooth, uv + d)
        + picture.Sample(smooth, uv + float2(d.x, -d.y)) + picture.Sample(smooth, uv + float2(-d.x, d.y))) * 0.25;
}";

fn compile(entry: PCSTR, target: PCSTR) -> Result<ID3DBlob, Error> {
    let mut code = None;
    // SAFETY: the source and its length are of one live string; the out-pointer is a local.
    unsafe { D3DCompile(SHADER.as_ptr().cast(), SHADER.len(), None, None, None, entry, target, 0, 0, &mut code, None) }?;
    code.ok_or_else(Error::empty)
}

pub(super) fn texture(device: &ID3D11Device, [w, h]: [u32; 2], bind: i32) -> Result<ID3D11Texture2D, Error> {
    let (usage, access) = if bind == 0 { (D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ.0) } else { (D3D11_USAGE_DEFAULT, 0) };
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: usage,
        BindFlags: bind as u32,
        CPUAccessFlags: access as u32,
        ..Default::default()
    };
    let mut made = None;
    // SAFETY: `desc` describes a valid texture; the out-pointer is a local.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut made)) }?;
    made.ok_or_else(Error::empty)
}

/// Copies a `w`x`h` staging texture into `dst`, rows packed.
pub(super) fn read_back(ctx: &ID3D11DeviceContext, staging: &ID3D11Texture2D, [w, h]: [u32; 2], dst: &mut Vec<u8>) -> Result<(), Error> {
    let row = w as usize * 4;
    dst.resize(row * h as usize, 0);
    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: the mapped rows are read inside Map/Unmap, RowPitch bytes apart, `h` of them.
    unsafe {
        ctx.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let read = if map.pData.is_null() {
            Err(Error::empty())
        } else {
            let pitch = map.RowPitch as usize;
            pack_rows(dst, std::slice::from_raw_parts(map.pData.cast::<u8>(), pitch * (h as usize - 1) + row), pitch, row);
            Ok(())
        };
        ctx.Unmap(staging, 0);
        read
    }
}

/// The COM objects are released when this is dropped.
pub(super) struct GpuShrink {
    pub from: [u32; 2],
    pub to: [u32; 2],
    whole: ID3D11Texture2D,
    whole_view: ID3D11ShaderResourceView,
    small: ID3D11Texture2D,
    small_view: ID3D11RenderTargetView,
    staging: ID3D11Texture2D,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
}

impl GpuShrink {
    pub fn new(device: &ID3D11Device, from: [u32; 2], to: [u32; 2]) -> Result<Self, Error> {
        let (vs, ps) = (compile(s!("vs"), s!("vs_4_0"))?, compile(s!("ps"), s!("ps_4_0"))?);
        let whole = texture(device, from, D3D11_BIND_SHADER_RESOURCE.0)?;
        let small = texture(device, to, D3D11_BIND_RENDER_TARGET.0)?;
        let desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            ..Default::default()
        };
        let (mut whole_view, mut small_view, mut vertex, mut pixel, mut sampler) = (None, None, None, None, None);
        // SAFETY: every object is of `device`, each blob is read while it lives, the
        // out-pointers are locals.
        unsafe {
            let code = |b: &ID3DBlob| std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize());
            device.CreateShaderResourceView(&whole, None, Some(&mut whole_view))?;
            device.CreateRenderTargetView(&small, None, Some(&mut small_view))?;
            device.CreateVertexShader(code(&vs), None, Some(&mut vertex))?;
            device.CreatePixelShader(code(&ps), None, Some(&mut pixel))?;
            device.CreateSamplerState(&desc, Some(&mut sampler))?;
        }
        Ok(Self {
            from,
            to,
            whole,
            whole_view: whole_view.ok_or_else(Error::empty)?,
            small,
            small_view: small_view.ok_or_else(Error::empty)?,
            staging: texture(device, to, 0)?,
            vertex: vertex.ok_or_else(Error::empty)?,
            pixel: pixel.ok_or_else(Error::empty)?,
            sampler: sampler.ok_or_else(Error::empty)?,
        })
    }

    /// The `from`-sized part of `picture` at `left`, `top`, as `to` pixels in `dst`.
    pub fn run(&self, ctx: &ID3D11DeviceContext, picture: &ID3D11Texture2D, left: u32, top: u32, dst: &mut Vec<u8>) -> Result<(), Error> {
        let area = D3D11_BOX { left, top, front: 0, right: left + self.from[0], bottom: top + self.from[1], back: 1 };
        let view = D3D11_VIEWPORT { Width: self.to[0] as f32, Height: self.to[1] as f32, MaxDepth: 1., ..Default::default() };
        // SAFETY: all objects are of the context's device and live through the call.
        unsafe {
            ctx.CopySubresourceRegion(&self.whole, 0, 0, 0, 0, picture, 0, Some(&area));
            ctx.OMSetRenderTargets(Some(&[Some(self.small_view.clone())]), None);
            ctx.RSSetViewports(Some(&[view]));
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vertex, None);
            ctx.PSSetShader(&self.pixel, None);
            ctx.PSSetShaderResources(0, Some(&[Some(self.whole_view.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.Draw(3, 0);
            ctx.CopyResource(&self.staging, &self.small);
        }
        read_back(ctx, &self.staging, self.to, dst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shrink::{Limits, Shrink, fit};
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
    use windows::Win32::Graphics::Direct3D11::{D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11CreateDevice};

    #[test]
    fn the_card_shrinks_as_the_cpu_does() {
        let (mut device, mut ctx) = (None::<ID3D11Device>, None::<ID3D11DeviceContext>);
        // SAFETY: the software device of Windows; the out-pointers are locals.
        unsafe { D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx)) }.unwrap();
        let (device, ctx) = (device.unwrap(), ctx.unwrap());
        // A desktop wider than the area, which starts at 8, 4; smooth ramps, each channel its own.
        let (desktop, area) = ([400u32, 300u32], [384u32, 216u32]);
        let pixel = |x: u32, y: u32| [(x * 255 / 400) as u8, (y * 255 / 300) as u8, ((x + y) * 255 / 700) as u8, 255];
        let all: Vec<u8> = (0..desktop[1]).flat_map(|y| (0..desktop[0]).flat_map(move |x| pixel(x, y))).collect();
        let cut: Vec<u8> = (4..4 + area[1]).flat_map(|y| (8..8 + area[0]).flat_map(move |x| pixel(x, y))).collect();
        let picture = texture(&device, desktop, D3D11_BIND_SHADER_RESOURCE.0).unwrap();
        // SAFETY: `all` holds the rows of the whole texture.
        unsafe { ctx.UpdateSubresource(&picture, 0, None, all.as_ptr().cast(), desktop[0] * 4, 0) };
        for limits in [(144, 0), (108, 0), (72, 0), (0, 308)].map(|(short, long)| Limits { short, long }) {
            let to = fit(area[0], area[1], limits).unwrap();
            let (mut card, mut cpu) = (Vec::new(), Vec::new());
            GpuShrink::new(&device, area, to.into()).unwrap().run(&ctx, &picture, 8, 4, &mut card).unwrap();
            Shrink::default().run(&cut, area.into(), &mut cpu, to);
            assert_eq!(card.len(), cpu.len());
            let worst = card.iter().zip(&cpu).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(worst <= Some(2), "{limits:?}: off by {worst:?}");
        }
    }
}
