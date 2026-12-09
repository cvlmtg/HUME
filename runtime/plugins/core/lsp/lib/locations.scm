;;; core:lsp/locations.scm — the locations drawer. See docs/architecture.md.

;; A non-null goto or references result as a list of locations.
(define (lsp/response-locations res)
  (if (json-array? res) (json-list res) (list res)))

;; Logs `message` when the answer held no locations. Locations with no place
;; to jump to are reported by `lsp/report-skipped!`.
(define (lsp/report-not-found! locations message)
  (when (null? locations) (log! 'info message)))

;; Warns once when `count` locations of an answer name no place to jump to.
(define (lsp/report-skipped! what count)
  (when (> count 0)
    (log! 'warning (string-append "lsp " what ": skipped " (number->string count)
                               (if (= count 1) " location" " locations")
                               " HUME cannot jump to"))))

;; Every location in an `lsp-request-all!` answer, in server order.
(define (lsp/answer-locations results)
  (concatenate (map lsp/response-locations (lsp/answers results))))

(define (lsp/place-display place)
  (string-append (path->display (hashmap-ref place 'path) #:relative (cwd)) ":"
                 (lsp/format-position (hashmap-ref place 'line)
                                      (hashmap-ref place 'grapheme-col-or-wire))))

;; The drawer row: `lsp/place-display`, all of it scoped when its column is a wire count.
(define (lsp/place-row place)
  (let ((text (lsp/place-display place)))
    (if (hashmap-ref place 'buffer)
        text
        (hashmap (make-default-comparator)
                 'text text
                 'spans (list (hashmap (make-default-comparator)
                                       'start-char 0 'end-char (string-length text)
                                       'scope "markup.italic"))))))

;; The open list's session, or #f: one at a time, since the drawer is one slot.
(define lsp/*locations* #f)

(define (lsp/end-locations-session!)
  (when lsp/*locations*
    (untrack-position! (hashmap-ref lsp/*locations* 'tracked))
    (set! lsp/*locations* #f)))

(define (lsp/close-locations!)
  (when lsp/*locations*
    (close-drawer! (hashmap-ref lsp/*locations* 'drawer))
    (lsp/end-locations-session!)))

(define (lsp/locations-on-select place drawer)
  (cond
    (place (lsp/jump-to! (hashmap-ref place 'location)))
    ((and lsp/*locations* (equal? (hashmap-ref lsp/*locations* 'drawer) drawer))
     (lsp/end-locations-session!))))

;; `session` listing `places`: each listed buffer's line count and the lines
;; of its rows, keyed by `buffer-key`, with the rows current.
(define (lsp/with-places session pane places)
  (let loop ((places places)
             (counts (hashmap (make-default-comparator) (buffer-key pane) (buffer-line-count pane)))
             (lines (hashmap (make-default-comparator))))
    (if (null? places)
        (hashmap-set (hashmap-set (hashmap-set session 'counts counts) 'lines lines)
                     'stale #f)
        (let ((buffer (hashmap-ref (car places) 'buffer)))
          (if buffer
              (let ((key (buffer-key buffer)))
                (loop (cdr places)
                      (if (hashmap-contains? counts key)
                          counts
                          (hashmap-set counts key (buffer-line-count buffer)))
                      (hashmap-set lines key (cons (hashmap-ref (car places) 'line)
                                                   (or (hashmap-ref/default lines key #f) '())))))
              (loop (cdr places) counts lines))))))

;; `places` are the rows to list; `tracked` is the request's position; `shape`
;; maps position params to request params.
(define (lsp/show-locations! pane tracked places method shape not-found)
  (lsp/end-locations-session!)
  (let ((drawer (show-drawer-list! (focused-pane) (lsp/payload-rows lsp/place-row places)
                                   lsp/locations-on-select)))
    (when drawer
      (keep-tracked-position! tracked)
      (set! lsp/*locations*
            (lsp/with-places
              (hashmap (make-default-comparator)
                       'drawer drawer 'tracked tracked 'pane pane
                       'method method 'shape shape 'not-found not-found 'seq 0)
              pane places)))))

;; ── Refresh ──

(define (lsp/swap-locations! session places)
  (if (lsp/refresh-drawer-list! (hashmap-ref session 'drawer) lsp/place-row places
                                lsp/locations-on-select cdr)
      (set! lsp/*locations* (lsp/with-places session (hashmap-ref session 'pane) places))
      (lsp/end-locations-session!)))

(define (lsp/apply-locations! drawer seq err results)
  (let ((session lsp/*locations*))
    (when (and session (equal? (hashmap-ref session 'drawer) drawer) (= (hashmap-ref session 'seq) seq))
      ((lsp/on-answers "locations"
         (lambda (results)
           ;; No server answered: the rows shown are still the best known.
           (unless (lsp/none-answered? results)
             (let* ((locations (lsp/answer-locations results))
                    (merged (lsp-locations->merged-places locations))
                    (places (hashmap-ref merged 'places)))
               (if (null? places)
                   (begin
                     (lsp/close-locations!)
                     (lsp/report-skipped! "locations" (hashmap-ref merged 'skipped))
                     (lsp/report-not-found! locations (hashmap-ref session 'not-found)))
                   (lsp/swap-locations! session places))))))
       err results))))

(define lsp/locations-key (lsp-supersede-key))

(define (lsp/refresh-locations!)
  (when lsp/*locations*
    (let* ((session lsp/*locations*)
           (params (and (drawer-selection (hashmap-ref session 'drawer))
                        (tracked-position-params (hashmap-ref session 'tracked)))))
      (if (not params)
          (lsp/end-locations-session!)
          (let ((seq (+ 1 (hashmap-ref session 'seq)))
                (drawer (hashmap-ref session 'drawer)))
            (set! lsp/*locations* (hashmap-set session 'seq seq))
            (lsp-request-all! (hashmap-ref session 'pane) (hashmap-ref session 'method)
                          ((hashmap-ref session 'shape) params)
                          (lambda (err results) (lsp/apply-locations! drawer seq err results))
                          #:allow-stale #t #:supersede lsp/locations-key))))))

(define lsp/refresh-locations (debounce 300 lsp/refresh-locations!))

;; Whether a hunk of `changes` covers one of `lines`, or adds or removes lines
;; at or above one.
(define (lsp/hunks-move-rows? changes lines)
  (and (pair? changes)
       (let* ((h (car changes))
              (start (hashmap-ref h 'old-start-line))
              (end (hashmap-ref h 'old-end-line))
              (shifts (not (= (- end start)
                              (- (hashmap-ref h 'new-end-line) (hashmap-ref h 'new-start-line))))))
         (or (find (lambda (line) (and (<= start line) (or shifts (< line end))))
                    lines)
             (lsp/hunks-move-rows? (cdr changes) lines)))))

(define (lsp/locations-text-changed pane changes)
  (when lsp/*locations*
    (let* ((session lsp/*locations*)
           (counts (hashmap-ref session 'counts))
           (key (buffer-key pane)))
      (when (and (hashmap-contains? counts key)
                 (or (hashmap-ref session 'stale)
                     (not changes)
                     (not (= (buffer-line-count pane) (hashmap-ref counts key)))
                     (lsp/hunks-move-rows?
                       changes (or (hashmap-ref/default (hashmap-ref session 'lines) key #f) '()))))
        (set! lsp/*locations* (hashmap-set session 'stale #t))
        (lsp/refresh-locations)))))

(register-hook! 'on-text-changed lsp/locations-text-changed)
