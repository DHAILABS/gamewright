"""Smoke the packaged WebGPU client in local Chrome. Requires Playwright and Vulkan."""

from playwright.sync_api import sync_playwright
import sys

with sync_playwright() as p:
    browser = p.chromium.launch(
        channel="chrome",
        headless=True,
        args=[
            "--enable-unsafe-webgpu",
            "--ignore-gpu-blocklist",
            "--enable-features=Vulkan",
            "--use-angle=vulkan",
            "--use-vulkan=native",
        ],
    )
    page = browser.new_page(viewport={"width": 1280, "height": 720})
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(sys.argv[1] + "#walk")
    page.locator("video").evaluate("video => video.play()")
    page.wait_for_function('document.querySelector("video").duration===12')
    page.click("#back")
    page.set_viewport_size({"width": 390, "height": 844})
    assert page.evaluate("document.documentElement.scrollWidth===390")
    page.set_viewport_size({"width": 1280, "height": 720})
    page.click("#watch")
    page.wait_for_function(
        'document.querySelector("video").currentTime>.25 && document.querySelector("video").duration===40'
    )
    page.keyboard.press("Escape")
    for quality in ("full", "auto"):
        page.select_option("#quality", quality)
        page.click("#play")
        page.wait_for_function(
            '!document.getElementById("screen").hidden||document.getElementById("message").textContent.length>0',
            timeout=75000,
        )
        assert not page.locator("#message").text_content(), page.locator(
            "#message"
        ).text_content()
        page.wait_for_function(
            'document.getElementById("task").textContent.includes("Relay")'
        )
        print(
            quality,
            page.locator("canvas").evaluate("e=>[e.width,e.height,e.dataset.tier]"),
        )
        page.click("#orbit")
        page.mouse.move(400, 350)
        page.mouse.down()
        page.mouse.move(470, 370)
        page.mouse.up()
        page.mouse.wheel(0, -140)
        page.keyboard.press("h")
        assert page.locator("#hud").is_hidden()
        page.keyboard.press("h")
        page.click("#orbit")
        page.click("#weather")
        page.click("#sound")
        if quality == "auto":
            page.keyboard.down("w")
            for i in range(3):
                page.wait_for_function(
                    '!document.getElementById("action").hidden', timeout=65000
                )
                page.keyboard.press("e")
                page.wait_for_function('document.getElementById("action").hidden')
                print("checkpoint", page.locator("#task").text_content())
                if not i:
                    page.click("#weather")
            page.wait_for_function(
                'document.getElementById("task").textContent.includes("complete")'
            )
            page.keyboard.up("w")
            assert not page.locator("#message").text_content()
        page.click("#quit")
    assert not errors, errors
    browser.close()
