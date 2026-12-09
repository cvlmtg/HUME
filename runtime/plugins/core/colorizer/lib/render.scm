;;; core:colorizer — render.scm. See README.md.

(define-record-type <colorizer/options>
  (colorizer/options enabled? mode named-languages max-render-chars)
  colorizer/options?
  (enabled? colorizer/options-enabled?)
  (mode colorizer/options-mode)
  (named-languages colorizer/options-named-languages)
  (max-render-chars colorizer/options-max-render-chars))

(define colorizer/source "colorizer")

(define colorizer/*buffers* (box (hashmap (make-default-comparator))))

(define colorizer/*sent* (box (hashmap (make-default-comparator))))

(define colorizer/*full* (box #f))

(define colorizer/full-warning
  (string-append "colorizer: the session holds as many scope names as it allows, "
                 "so a color not painted before stays unpainted"))

;; ── Buffer state ──────────────────────────────────────────────────────────────

(define-record-type <colorizer/state>
  (colorizer/state enabled? generation names? ranges lines)
  colorizer/state?
  (enabled? colorizer/state-enabled?)
  (generation colorizer/state-generation)
  (names? colorizer/state-names?)
  (ranges colorizer/state-ranges)
  (lines colorizer/state-lines))

(define (colorizer/entry pane)
  (hashmap-ref/default (unbox colorizer/*buffers*) (buffer-key pane) #f))

(define (colorizer/put-entry! pane entry)
  (set-box! colorizer/*buffers*
            (hashmap-set (unbox colorizer/*buffers*) (buffer-key pane) entry)))

(define (colorizer/track-buffer! pane options)
  (unless (colorizer/entry pane)
    (colorizer/put-entry! pane (colorizer/state (colorizer/options-enabled? options) #f #f #f
                                                (box (hashmap (make-default-comparator)))))))

(define (colorizer/remove-buffer! pane)
  (set-box! colorizer/*buffers*
            (hashmap-delete (unbox colorizer/*buffers*) (buffer-key pane))))

(define (colorizer/toggle-enabled! pane)
  (let* ([state (colorizer/entry pane)]
         [on? (not (colorizer/state-enabled? state))])
    (colorizer/put-entry! pane (colorizer/state on?
                                                (colorizer/state-generation state)
                                                (colorizer/state-names? state)
                                                #f
                                                (colorizer/state-lines state)))
    on?))

;; ── Styles ────────────────────────────────────────────────────────────────────

(define (colorizer/linear-channel hex i)
  (colorizer/srgb->linear (/ (string->number (substring hex i (+ i 2)) 16) 255.0)))

(define (colorizer/luminance hex)
  (+ (* 0.2126 (colorizer/linear-channel hex 0))
     (* 0.7152 (colorizer/linear-channel hex 2))
     (* 0.0722 (colorizer/linear-channel hex 4))))

(define (colorizer/style scope hex background?)
  (let ([color (string-append "#" hex)])
    (if background?
        (hashmap (make-default-comparator)
                 'scope scope
                 'bg color
                 'fg (if (> (colorizer/luminance hex) 0.179) "#000000" "#ffffff"))
        (hashmap (make-default-comparator) 'scope scope 'fg color))))

;; ── Rendering ─────────────────────────────────────────────────────────────────

(define (colorizer/render-pieces pane ranges names? budget lines)
  (colorizer/scan (map (lambda (range)
                         (colorizer/group (buffer-lines pane #:range range)
                                          (line->char-offset pane (hashmap-ref range 'start-line))))
                       ranges)
                  budget
                  lines
                  names?))

(define (colorizer/highlight! pane spans)
  (guard (err (#t (if (string-contains (error-text err) "too many distinct scope names")
          #f
          (raise err))))
    (begin (set-extra-highlights! pane colorizer/source spans) #t)))

(define (colorizer/paint! pane options ranges names? lines)
  (let* ([background? (equal? (colorizer/options-mode options) 'background)]
         [prefix (if background? "colorizer.bg." "colorizer.fg.")]
         [full? (unbox colorizer/*full*)])
    (let loop ([ps (colorizer/render-pieces pane ranges names?
                                            (colorizer/options-max-render-chars options) lines)]
               [spans '()]
               [fresh (hashmap (make-default-comparator))])
      (if (null? ps)
          (let ([hexes (hashmap-keys fresh)]
                [spans (reverse spans)])
            (unless (null? hexes)
              (set-scope-styles!
                (map (lambda (hex) (colorizer/style (hashmap-ref fresh hex) hex background?)) hexes)))
            (cond
              [full? (set-extra-highlights! pane colorizer/source spans)]
              [(colorizer/highlight! pane spans)
               (for-each (lambda (hex) (colorizer/box-insert! colorizer/*sent* hex (hashmap-ref fresh hex)))
                         hexes)]
              [else
               (set-box! colorizer/*full* #t)
               (log! 'warning colorizer/full-warning)
               (colorizer/paint! pane options ranges names? lines)]))
          (let* ([piece (car ps)]
                 [hex (caddr piece)]
                 [sent (hashmap-ref/default (unbox colorizer/*sent*) hex #f)]
                 [known (or sent (hashmap-ref/default fresh hex #f))]
                 [scope (or known (string-append prefix hex))])
            (if (and full? (not sent))
                (loop (cdr ps) spans fresh)
                (loop (cdr ps)
                      (cons (hashmap (make-default-comparator) 'start-char (car piece) 'end-char (cadr piece) 'scope scope) spans)
                      (if known fresh (hashmap-set fresh hex scope)))))))))

(define (colorizer/shown-ranges pane)
  (let ([shown (buffer-viewport-ranges pane)])
    (list-sort (lambda (a b) (< (hashmap-ref a 'start-line) (hashmap-ref b 'start-line))) (append (hashmap-ref shown 'ranges) (hashmap-ref shown 'headers)))))

(define (colorizer/render-buffer! pane options)
  (when (buffer-live? pane)
    (colorizer/track-buffer! pane options)
    (let ([state (colorizer/entry pane)])
      (when (colorizer/state-enabled? state)
        (let* ([ranges (colorizer/shown-ranges pane)]
               [generation (buffer-generation pane)]
               [names? (and (member (get-buffer-option pane "language")
                                    (colorizer/options-named-languages options))
                            #t)]
               [same-text? (and (equal? generation (colorizer/state-generation state))
                                (eq? names? (colorizer/state-names? state)))])
          (unless (or (null? ranges)
                      (and same-text? (equal? ranges (colorizer/state-ranges state))))
            (let ([lines (if same-text? (colorizer/state-lines state) (box (hashmap (make-default-comparator))))])
              (colorizer/paint! pane options ranges names? lines)
              (colorizer/put-entry! pane (colorizer/state #t generation names? ranges lines)))))))))

(define (colorizer/clear! pane)
  (set-extra-highlights! pane colorizer/source '()))
