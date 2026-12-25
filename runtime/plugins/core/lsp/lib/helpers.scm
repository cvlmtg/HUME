;;; core:lsp/helpers.scm — shared helpers. See docs/architecture.md.

;; ── Capabilities ────────────────────────────────────────────────────────────

;; `cap` is a server's `(lsp-capability …)`: `#t`, an options object, or `#f`.
(define (lsp/cap-field cap field default)
  (if (json-object? cap) (json-ref-or cap default field) default))

(define (lsp/cap-flag? cap field)
  (equal? (lsp/cap-field cap field #f) #t))

;; `(proceed servers)` with `lsp-route`'s servers, or its error. See docs/architecture.md, "Guards".
(define (lsp/with-servers pane what proceed #:feature [feature #f] #:method [method #f])
  (let ((route (lsp-route pane #:feature feature #:method method)))
    (if (hashmap-ref route 'err)
        (lsp/report-error! what (hashmap-ref route 'err))
        (proceed (hashmap-ref route 'servers)))))

;; Jumps the focused pane to `location`, logging when its place no longer exists.
(define (lsp/jump-to! location)
  (unless (and location (goto-location! (focused-pane) location))
    (log! 'warning "lsp: the location no longer exists")))

(define (lsp/payload-rows row-text items)
  (map (lambda (item) (cons (row-text item) item)) items))

;; See docs/architecture.md, "Drawer refresh".
(define (lsp/refresh-drawer-list! token row-text items on-select pick-row)
  (let ((selection (drawer-selection token)))
    (and selection
         (drawer-update-list! token (lsp/payload-rows row-text items) on-select
                              #:selected (pick-row selection)))))

;; ── Trigger-char lifecycle ──────────────────────────────────────────────────

;;; A server's `triggerCharacters` strings, as chars.
(define (lsp/trigger-chars strings)
  (map (lambda (s)
         (if (= (string-length s) 1)
             (string-ref s 0)
             (error (string-append "lsp: trigger character \"" s "\" is not one character"))))
       strings))

(define (lsp/setup-trigger-chars! feature source-name extra-chars on-trigger)
  (define (set-chars! buffer server chars)
    (if on-trigger
        (set-attachment-hook-triggers! buffer source-name server feature chars)
        (set-attachment-completion-triggers! buffer source-name server feature chars)))
  (register-hook! 'on-lsp-attach
    (lambda (buffer server)
      (let ((tc (lsp/cap-field (lsp-capability server #:feature feature) "triggerCharacters" #f)))
        (set-chars! buffer server
                    (append extra-chars (if tc (lsp/trigger-chars (json-list tc)) (list)))))))
  (when on-trigger
    (register-hook! 'on-trigger-char
      (lambda (pane ch source)
        (when (equal? source source-name)
          (on-trigger pane ch))))))

;; See docs/architecture.md, "Response conventions".
(define (lsp/report-error! what err)
  (log! (if (memq (hashmap-ref err 'kind) '(unavailable stopped)) 'info 'error)
        (string-append "lsp " what ": " (hashmap-ref err 'message))))

;; The non-error, non-null entries of an `lsp-request-all!` answer, in server order.
(define (lsp/answered results)
  (remove (lambda (r) (or (hashmap-ref r 'err) (eq? (hashmap-ref r 'result) 'null)))
          results))

;; Their results.
(define (lsp/answers results)
  (map (lambda (r) (hashmap-ref r 'result)) (lsp/answered results)))

;; The elements of every server's array answer, in server order.
(define (lsp/answer-items results)
  (append-map json-list (lsp/answers results)))

;; Whether an `lsp-request-all!` answer has entries and every one is an error.
(define (lsp/none-answered? results)
  (and (pair? results)
       (every (lambda (r) (hashmap-ref r 'err)) results)))

;; Reports each server's error in an `lsp-request-all!` answer.
(define (lsp/report-answer-errors! what results)
  (for-each (lambda (r) (when (hashmap-ref r 'err) (lsp/report-error! what (hashmap-ref r 'err))))
            results))

;; See docs/architecture.md, "Multi-server answers".
(define (lsp/on-answers what proceed)
  (lambda (err results)
    (if err
        (lsp/report-error! what err)
        (begin
          (lsp/report-answer-errors! what results)
          (proceed results)))))

;; ── Position formatting ─────────────────────────────────────────────────────

(define (lsp/format-column col)
  (number->string (+ 1 col)))

(define (lsp/format-position line col)
  (string-append (number->string (+ 1 line)) ":" (lsp/format-column col)))

;; ── List rows ───────────────────────────────────────────────────────────────

(define (lsp/row-span start end scope)
  (hash 'start-char start 'end-char end 'scope scope))
