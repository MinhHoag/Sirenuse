use super::*;
use windows::Win32::Graphics::{
    Direct3D::D3D_DRIVER_TYPE_HARDWARE,
    Direct3D11::*,
    Dxgi::{Common::*, *},
};

// Fullscreen is opaque. Present its back buffer directly to DWM instead of
// copying an HWND render target through the GDI redirection surface.
pub(super) struct Flip {
    context: ID2D1DeviceContext,
    chain: IDXGISwapChain1,
}

impl Flip {
    pub(super) fn new(
        hwnd: HWND,
        factory: &ID2D1Factory,
        width: u32,
        height: u32,
    ) -> Result<(ID2D1RenderTarget, Self)> {
        unsafe {
            let mut device = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
            let device = device.unwrap();
            let dxgi: IDXGIDevice = device.cast()?;
            let dx_factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let context = factory
                .cast::<ID2D1Factory1>()?
                .CreateDevice(&dxgi)?
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let chain = dx_factory.CreateSwapChainForHwnd(
                &device,
                hwnd,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: width,
                    Height: height,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                    AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                    ..Default::default()
                },
                None,
                None,
            )?;
            dx_factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
            let flip = Self { context, chain };
            flip.bind()?;
            Ok((flip.context.cast()?, flip))
        }
    }
    fn bind(&self) -> Result<()> {
        unsafe {
            let surface: IDXGISurface = self.chain.GetBuffer(0)?;
            let target = self.context.CreateBitmapFromDxgiSurface(
                &surface,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_IGNORE,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..Default::default()
                }),
            )?;
            self.context.SetTarget(&target);
            Ok(())
        }
    }
    pub(super) fn present(&self) -> Result<()> {
        match unsafe { self.chain.Present(1, DXGI_PRESENT(0)) } {
            DXGI_ERROR_DEVICE_REMOVED | DXGI_ERROR_DEVICE_RESET => {
                Err(windows::Win32::Foundation::D2DERR_RECREATE_TARGET.into())
            }
            status => status.ok(),
        }
    }
}

impl Canvas {
    pub(crate) fn resize(&self, width: u32, height: u32) -> Result<()> {
        unsafe {
            if let Some(flip) = &self.flip {
                flip.context.SetTarget(None);
                flip.chain.ResizeBuffers(
                    0,
                    width,
                    height,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
                flip.bind()
            } else {
                self.rt
                    .cast::<ID2D1HwndRenderTarget>()?
                    .Resize(&D2D_SIZE_U { width, height })
            }
        }
    }
}
