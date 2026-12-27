;;; core:colorizer — render.scm. See README.md.

(define-record-type <colorizer/options>
  (colorizer/options enabled? mode named-languages max-render-chars)
  colorizer/options?
  (enabled? colorizer/options-enabled?)
  (mode colorizer/options-mode)
  (named-languages colorizer/options-named-languages)
  (max-render-chars colorizer/options-max-render-chars))

(define colorizer/source "colorizer")

(define colorizer/*buffers* (box (hash)))

(define colorizer/*sent* (box (hash)))

(define colorizer/*full* (box #f))

(define colorizer/full-warning
  (string-append "colorizer: the session holds as many scope names as it allows, "
                 "so a color not painted before stays unpainted"))

;; ── Buffer state ──────────────────────────────────────────────────────────────

(define-record-type <colorizer/state>
  (colorizer/state enabled? generation language ranges palette)
  colorizer/state?
  (enabled? colorizer/state-enabled?)
  (generation colorizer/state-generation)
  (language colorizer/state-language)
  (ranges colorizer/state-ranges)
  (palette colorizer/state-palette))

(define (colorizer/entry buffer)
  (hashmap-ref/default (unbox colorizer/*buffers*) (pane-buffer buffer) #f))

(define (colorizer/put-entry! buffer entry)
  (set-box! colorizer/*buffers*
            (hashmap-set (unbox colorizer/*buffers*) (pane-buffer buffer) entry)))

(define (colorizer/unpainted enabled?)
  (colorizer/state enabled? #f #f #f #f))

(define (colorizer/track-buffer! buffer options)
  (unless (colorizer/entry buffer)
    (colorizer/put-entry! buffer (colorizer/unpainted (colorizer/options-enabled? options)))))

(define (colorizer/remove-buffer! buffer)
  (set-box! colorizer/*buffers*
            (hashmap-delete (unbox colorizer/*buffers*) (pane-buffer buffer))))

(define (colorizer/toggle-enabled! pane)
  (let ([on? (not (colorizer/state-enabled? (colorizer/entry pane)))])
    (colorizer/put-entry! pane (colorizer/unpainted on?))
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
        (hash 'scope scope
              'bg color
              'fg (if (> (colorizer/luminance hex) 0.179) "#000000" "#ffffff"))
        (hash 'scope scope 'fg color))))

;; ── Rendering ─────────────────────────────────────────────────────────────────

(define (colorizer/render-pieces buffer ranges names? palette budget)
  (colorizer/scan (map (lambda (range)
                         (colorizer/group (buffer-lines buffer #:range range)
                                          (line->char-offset buffer (hashmap-ref range 'start-line))))
                       ranges)
                  budget
                  names?
                  palette))

(define (colorizer/highlight! buffer spans)
  (guard (err (#t (if (string-contains (error-text err) "too many distinct scope names")
          #f
          (raise err))))
    (begin (set-extra-highlights! buffer colorizer/source spans) #t)))

(define (colorizer/paint! buffer options ranges names? palette)
  (let* ([background? (eq? (colorizer/options-mode options) 'background)]
         [prefix (if background? "colorizer.bg." "colorizer.fg.")]
         [full? (unbox colorizer/*full*)])
    (let loop ([ps (colorizer/render-pieces buffer ranges names? palette
                                            (colorizer/options-max-render-chars options))]
               [spans '()]
               [fresh (hash)])
      (if (null? ps)
          (let ([hexes (hashmap-keys fresh)])
            (unless (null? hexes)
              (set-scope-styles!
                (map (lambda (hex) (colorizer/style (hashmap-ref fresh hex) hex background?)) hexes)))
            (cond
              [full? (set-extra-highlights! buffer colorizer/source spans)]
              [(colorizer/highlight! buffer spans)
               (for-each (lambda (hex) (colorizer/box-insert! colorizer/*sent* hex (hashmap-ref fresh hex)))
                         hexes)]
              [else
               (set-box! colorizer/*full* #t)
               (log! 'warning colorizer/full-warning)
               (colorizer/paint! buffer options ranges names? palette)]))
          (let* ([piece (car ps)]
                 [hex (caddr piece)]
                 [sent (hashmap-ref/default (unbox colorizer/*sent*) hex #f)]
                 [known (or sent (hashmap-ref/default fresh hex #f))]
                 [scope (or known (string-append prefix hex))])
            (if (and full? (not sent))
                (loop (cdr ps) spans fresh)
                (loop (cdr ps)
                      (cons (hash 'start-char (car piece) 'end-char (cadr piece) 'scope scope) spans)
                      (if known fresh (hashmap-set fresh hex scope)))))))))

(define (colorizer/line-ranges start end)
  (if (< start end)
      (list (hash 'start-line start 'end-line end))
      '()))

(define (colorizer/minus range taken)
  (let ([start (hashmap-ref range 'start-line)]
        [end (hashmap-ref range 'end-line)])
    (append (colorizer/line-ranges start (min end (hashmap-ref taken 'start-line)))
            (colorizer/line-ranges (max start (hashmap-ref taken 'end-line)) end))))

(define (colorizer/untaken range taken)
  (fold (lambda (t pieces) (append-map (lambda (piece) (colorizer/minus piece t)) pieces))
        (colorizer/line-ranges (hashmap-ref range 'start-line) (hashmap-ref range 'end-line))
        taken))

;; Claim order: README.md, "Render budget".
(define (colorizer/shown-ranges buffer)
  (let loop ([ranges (append (map pane-viewport-range (buffer-panes buffer))
                             (hashmap-ref (buffer-viewport-ranges buffer) 'headers))]
             [taken '()])
    (if (null? ranges)
        (reverse taken)
        (loop (cdr ranges) (append-reverse (colorizer/untaken (car ranges) taken) taken)))))

(define (colorizer/render-buffer! buffer options)
  (when (buffer-live? buffer)
    (colorizer/track-buffer! buffer options)
    (let ([state (colorizer/entry buffer)])
      (when (colorizer/state-enabled? state)
        (let* ([ranges (colorizer/shown-ranges buffer)]
               [generation (buffer-generation buffer)]
               [language (get-buffer-option buffer "language")]
               [unchanged? (and (equal? generation (colorizer/state-generation state))
                                (equal? language (colorizer/state-language state)))])
          (unless (or (null? ranges)
                      (and unchanged? (equal? ranges (colorizer/state-ranges state))))
            (let ([palette (if unchanged?
                               (colorizer/state-palette state)
                               (colorizer/read-palette
                                buffer
                                language
                                (colorizer/options-max-render-chars options)
                                (colorizer/state-palette state)))])
              (colorizer/paint! buffer options ranges
                                (member language (colorizer/options-named-languages options))
                                (and palette (colorizer/palette-colors palette)))
              (colorizer/put-entry! buffer
                                    (colorizer/state #t generation language ranges palette)))))))))

(define (colorizer/clear! pane)
  (set-extra-highlights! pane colorizer/source '()))
