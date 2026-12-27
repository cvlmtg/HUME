;;; core:colorizer — plugin.scm. See README.md.

(include "lib/names.scm")
(include "lib/convert.scm")
(include "lib/scan.scm")
(include "lib/palette.scm")
(include "lib/render.scm")

;; ── Config ────────────────────────────────────────────────────────────────────

(define colorizer/cfg (plugin-config))
(define colorizer/opts
  (colorizer/options
    (call! "stdlib/config-boolean" "core:colorizer" colorizer/cfg 'enabled #t)
    (call! "stdlib/config-enum" "core:colorizer" colorizer/cfg 'mode 'background
           '(background foreground))
    (call! "stdlib/config-list" "core:colorizer" colorizer/cfg 'named-languages
           '("css" "scss" "less"))
    (call! "stdlib/config-integer" "core:colorizer" colorizer/cfg 'max-render-chars 8000 1)))

;; ── Rendering ─────────────────────────────────────────────────────────────────

(define (colorizer/render! buffer)
  (colorizer/render-buffer! buffer colorizer/opts))

(define colorizer/render-soon!
  (debounce-by 50 colorizer/render!))

;; ── Lifecycle ─────────────────────────────────────────────────────────────────

(register-hook! 'on-viewport-changed
  (lambda (pane range headers) (colorizer/render! pane)))

(register-hook! 'on-text-changed
  (lambda (buffer changes) (colorizer/render-soon! buffer)))

(register-hook! 'on-language-set
  (lambda (buffer language) (colorizer/render! buffer)))

(register-hook! 'on-buffer-close
  (lambda (buffer) (colorizer/remove-buffer! buffer)))

;; ── Commands ──────────────────────────────────────────────────────────────────

(define (colorizer/toggle! pane)
  (colorizer/track-buffer! pane colorizer/opts)
  (if (colorizer/toggle-enabled! pane)
      (colorizer/render! pane)
      (colorizer/clear! pane)))

(define colorizer/toggle-doc
  "Toggle painting color literals in the buffer.")

(define-command! "colorizer/toggle" colorizer/toggle-doc colorizer/toggle!)

(define-typed-command! "toggle-colorizer" colorizer/toggle-doc colorizer/toggle!)
