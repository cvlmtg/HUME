;;; core:colorizer — scan.scm. See README.md.

(define-record-type <colorizer/group>
  (colorizer/group lines offset)
  colorizer/group?
  (lines colorizer/group-lines)
  (offset colorizer/group-offset))

(define colorizer/*unclosed* (box #f))

(define-syntax colorizer/letter-code?
  (syntax-rules ()
    [(_ e) (let ([k e]) (if (< k 97) (and (<= 65 k) (<= k 90)) (<= k 122)))]))

(define-syntax colorizer/digit-code?
  (syntax-rules ()
    [(_ e) (let ([k e]) (and (<= 48 k) (<= k 57)))]))

(define-syntax colorizer/word-code?
  (syntax-rules ()
    [(_ e) (let ([k e])
             (or (colorizer/letter-code? k) (colorizer/digit-code? k) (= k 95) (= k 45)))]))

(define-syntax colorizer/sign-code?
  (syntax-rules ()
    [(_ e) (let ([k e]) (or (= k 43) (= k 45)))]))

(define-syntax colorizer/space-code?
  (syntax-rules ()
    [(_ e) (let ([k e]) (or (= k 32) (= k 9) (= k 13) (= k 12)))]))

(define colorizer/functions
  (hash "rgb" 'rgb "rgba" 'rgb "hsl" 'hsl "hsla" 'hsl "oklch" 'oklch))

(define colorizer/degrees-per-unit
  (hash "deg" 1.0 "grad" 0.9 "rad" (/ 45.0 (atan 1.0)) "turn" 360.0))

(define-syntax colorizer/code-at
  (syntax-rules ()
    [(_ text i) (let ([t text] [k i])
                  (if (< k (string-length t)) (char->integer (string-ref t k)) -1))]))

;; ── Hex literals ──────────────────────────────────────────────────────────────

(define (colorizer/hex-color text start n)
  (let ([digits (string-downcase (substring text start (+ start (if (< n 6) 3 6))))])
    (if (< n 6)
        (let ([r (string-ref digits 0)] [g (string-ref digits 1)] [b (string-ref digits 2)])
          (string r r g g b b))
        digits)))

(define (colorizer/hex-literal text start names?)
  (let loop ([i start] [letter? #f])
    (let* ([n (- i start)]
           [k (if (< n 9) (colorizer/code-at text i) -1)])
      (cond
        [(colorizer/digit-code? k) (loop (+ i 1) letter?)]
        [(or (and (<= 97 k) (<= k 102)) (and (<= 65 k) (<= k 70))) (loop (+ i 1) #t)]
        [(and (not (colorizer/word-code? (colorizer/code-at text i)))
              (or (= n 6) (= n 8) (and (or (= n 3) (= n 4)) (or names? letter?))))
         n]
        [else #f]))))

;; ── Call cursor ───────────────────────────────────────────────────────────────

(define-record-type <colorizer/cursor>
  (colorizer/cursor text pos)
  colorizer/cursor?
  (text colorizer/cursor-text)
  (pos colorizer/cursor-pos set-colorizer/cursor-pos!))

(define-syntax colorizer/peek-at
  (syntax-rules ()
    [(_ c ahead) (colorizer/code-at (colorizer/cursor-text c) (+ (colorizer/cursor-pos c) ahead))]))

(define (colorizer/peek c)
  (colorizer/peek-at c 0))

(define (colorizer/next-is? c k)
  (= (colorizer/peek-at c 1) k))

(define (colorizer/advance! c)
  (set-colorizer/cursor-pos! c (+ (colorizer/cursor-pos c) 1)))

;; ── Call tokens ───────────────────────────────────────────────────────────────

(define (colorizer/comment! c)
  (let ([k (colorizer/peek c)])
    (cond
      [(= k -1) #f]
      [(and (= k 42) (colorizer/next-is? c 47))
       (begin (colorizer/advance! c) (colorizer/advance! c) #t)]
      [else (begin (colorizer/advance! c) (colorizer/comment! c))])))

(define (colorizer/skip! c)
  (let ([k (colorizer/peek c)])
    (cond
      [(colorizer/space-code? k) (begin (colorizer/advance! c) (colorizer/skip! c))]
      [(and (= k 47) (colorizer/next-is? c 42)) (colorizer/skip-comment! c)]
      [else #t])))

(define (colorizer/skip-comment! c)
  (let ([start (colorizer/cursor-pos c)]
        [unclosed (unbox colorizer/*unclosed*)])
    (and (not (and unclosed (>= start unclosed)))
         (begin
           (colorizer/advance! c)
           (colorizer/advance! c)
           (if (colorizer/comment! c)
               (colorizer/skip! c)
               (begin (set-box! colorizer/*unclosed* start) #f))))))

(define (colorizer/letters! c)
  (let ([start (colorizer/cursor-pos c)])
    (let skip ()
      (when (colorizer/letter-code? (colorizer/peek c))
        (colorizer/advance! c)
        (skip)))
    (string-downcase (substring (colorizer/cursor-text c) start (colorizer/cursor-pos c)))))

(define (colorizer/digits! c)
  (when (colorizer/digit-code? (colorizer/peek c))
    (colorizer/advance! c)
    (colorizer/digits! c)))

(define (colorizer/sign! c)
  (when (colorizer/sign-code? (colorizer/peek c))
    (colorizer/advance! c)))

(define (colorizer/dot-digit? c)
  (and (= (colorizer/peek c) 46)
       (colorizer/digit-code? (colorizer/peek-at c 1))))

(define (colorizer/exponent? c)
  (let ([k (colorizer/peek c)]
        [next (colorizer/peek-at c 1)])
    (and (or (= k 101) (= k 69))
         (or (colorizer/digit-code? next)
             (and (colorizer/sign-code? next)
                  (colorizer/digit-code? (colorizer/peek-at c 2)))))))

(define (colorizer/number! c)
  (let ([start (colorizer/cursor-pos c)])
    (colorizer/sign! c)
    (and (or (colorizer/digit-code? (colorizer/peek c)) (colorizer/dot-digit? c))
         (begin
           (colorizer/digits! c)
           (when (colorizer/dot-digit? c)
             (colorizer/advance! c)
             (colorizer/digits! c))
           (when (colorizer/exponent? c)
             (colorizer/advance! c)
             (colorizer/sign! c)
             (colorizer/digits! c))
           (let ([n (string->number
                     (substring (colorizer/cursor-text c) start (colorizer/cursor-pos c)))])
             (and n
                  (let ([x (inexact n)])
                    (and (finite? x) x))))))))

(define colorizer/none (cons 'none 0.0))

(define (colorizer/value! c)
  (let ([k (colorizer/peek c)])
    (cond
      [(or (colorizer/digit-code? k) (colorizer/sign-code? k) (= k 46))
       (let ([n (colorizer/number! c)])
         (and n
              (let ([k (colorizer/peek c)])
                (cond
                  [(= k 37) (begin (colorizer/advance! c) (cons 'percent n))]
                  [(colorizer/letter-code? k)
                   (let ([scale (hashmap-ref/default colorizer/degrees-per-unit (colorizer/letters! c) #f)])
                     (and scale (cons 'angle (* n scale))))]
                  [else (cons 'number n)]))))]
      [(colorizer/letter-code? k)
       (and (equal? (colorizer/letters! c) "none") colorizer/none)]
      [else #f])))

(define (colorizer/arg! c)
  (let ([v (colorizer/value! c)])
    (and v (colorizer/skip! c) v)))

(define (colorizer/comma-arg! c)
  (and (= (colorizer/peek c) 44)
       (begin (colorizer/advance! c) (colorizer/skip! c))
       (colorizer/arg! c)))

;; ── Call values ───────────────────────────────────────────────────────────────

(define (colorizer/scaled v number-unit percent-unit angle?)
  (let ([kind (car v)])
    (cond
      [(eq? kind 'number) (and number-unit (/ (cdr v) number-unit))]
      [(eq? kind 'percent) (and percent-unit (/ (cdr v) percent-unit))]
      [(eq? kind 'angle) (and angle? (cdr v))]
      [else (cdr v)])))

(define (colorizer/none? v)
  (eq? (car v) 'none))

(define (colorizer/hue-arg v)
  (colorizer/scaled v 1.0 #f #t))

(define (colorizer/color function legacy? v1 v2 v3)
  (and (not (and legacy? (or (colorizer/none? v1) (colorizer/none? v2) (colorizer/none? v3))))
       (cond
         [(eq? function 'rgb)
          (and (or (not legacy?) (and (eq? (car v1) (car v2)) (eq? (car v2) (car v3))))
               (let ([r (colorizer/scaled v1 255.0 100.0 #f)]
                     [g (colorizer/scaled v2 255.0 100.0 #f)]
                     [b (colorizer/scaled v3 255.0 100.0 #f)])
                 (and r g b (colorizer/rgb->hex r g b))))]
         [(eq? function 'hsl)
          (let ([h (colorizer/hue-arg v1)]
                [s (colorizer/scaled v2 (if legacy? #f 100.0) 100.0 #f)]
                [l (colorizer/scaled v3 (if legacy? #f 100.0) 100.0 #f)])
            (and h s l (colorizer/hsl->hex h s l)))]
         [else
          (and (not legacy?)
               (let ([lightness (colorizer/scaled v1 1.0 100.0 #f)]
                     [chroma (colorizer/scaled v2 1.0 250.0 #f)]
                     [hue (colorizer/hue-arg v3)])
                 (and lightness chroma hue (colorizer/oklch->hex lightness chroma hue))))])))

;; ── Calls ─────────────────────────────────────────────────────────────────────

(define (colorizer/alpha? v legacy?)
  (and v
       (not (eq? (car v) 'angle))
       (not (and legacy? (colorizer/none? v)))))

(define (colorizer/alpha! c legacy?)
  (let ([k (colorizer/peek c)])
    (cond
      [(and legacy? (= k 44)) (colorizer/alpha? (colorizer/comma-arg! c) #t)]
      [(and (not legacy?) (= k 47))
       (begin (colorizer/advance! c)
              (and (colorizer/skip! c) (colorizer/alpha? (colorizer/arg! c) #f)))]
      [else #t])))

(define (colorizer/close! c)
  (and (= (colorizer/peek c) 41)
       (begin (colorizer/advance! c) #t)))

(define (colorizer/call function c)
  (and (colorizer/skip! c)
       (let ([v1 (colorizer/arg! c)])
         (and v1
              (let* ([legacy? (= (colorizer/peek c) 44)]
                     [next-arg! (if legacy? colorizer/comma-arg! colorizer/arg!)]
                     [v2 (next-arg! c)]
                     [v3 (and v2 (next-arg! c))])
                (and v3
                     (colorizer/alpha! c legacy?)
                     (colorizer/close! c)
                     (colorizer/color function legacy? v1 v2 v3)))))))

;; ── Lines ─────────────────────────────────────────────────────────────────────

(define (colorizer/any-key table)
  (string-append "(?i:" (string-join (hashmap-keys table) "|") ")"))

(define (colorizer/candidates-regex names? values?)
  (regex (string-append "#|" (colorizer/any-key colorizer/functions) "\\("
                        (if names? (string-append "|" (colorizer/any-key colorizer/names)) "")
                        (if values? "|=[ \\t]*[\"']" ""))))

(define colorizer/candidates (colorizer/candidates-regex #f #f))

(define colorizer/candidates-with-names (colorizer/candidates-regex #t #f))

(define colorizer/candidates-with-values (colorizer/candidates-regex #f #t))

(define colorizer/candidates-with-names-and-values (colorizer/candidates-regex #t #t))

(define (colorizer/call-piece function text start after offset)
  (let* ([c (colorizer/cursor text after)]
         [hex (colorizer/call function c)])
    (and hex (list (+ offset start) (+ offset (colorizer/cursor-pos c)) hex))))

(define (colorizer/word-piece text start offset names?)
  (let count ([end start])
    (if (colorizer/letter-code? (colorizer/code-at text end))
        (count (+ end 1))
        (let* ([n (- end start)]
               [k (colorizer/code-at text end)]
               [call? (= k 40)]
               [name? (and names?
                           (<= n colorizer/longest-name)
                           (not (colorizer/word-code? k)))]
               [word (and (or call? name?) (string-downcase (substring text start end)))]
               [function (and call? (hashmap-ref/default colorizer/functions word #f))])
          (if function
              (colorizer/call-piece function text start (+ end 1) offset)
              (let ([hex (and name? (hashmap-ref/default colorizer/names word #f))])
                (and hex (list (+ offset start) (+ offset end) hex))))))))

(define (colorizer/hex-piece text start offset names?)
  (let ([n (colorizer/hex-literal text (+ start 1) names?)])
    (and n (list (+ offset start) (+ offset start 1 n) (colorizer/hex-color text (+ start 1) n)))))

(define (colorizer/quote-end text open)
  (string-contains text (substring text open (+ open 1)) (+ open 1)))

(define (colorizer/value-piece text start offset palette)
  (let* ([end (colorizer/quote-end text (- start 1))]
         [hex (and end (hashmap-ref/default palette (substring text start end) #f))])
    (and hex (list (+ offset start) (+ offset end) hex))))

(define (colorizer/piece text hit offset names? palette)
  (let* ([start (car hit)]
         [k (char->integer (string-ref text start))])
    (if (= k 61)
        (colorizer/value-piece text (cdr hit) offset palette)
        (let ([prev (if (= start 0) -1 (colorizer/code-at text (- start 1)))])
          (cond
            [(colorizer/word-code? prev) #f]
            [(= k 35) (and (not (= prev 38)) (colorizer/hex-piece text start offset names?))]
            [else (colorizer/word-piece text start offset names?)])))))

(define (colorizer/scan-hits hits text offset names? palette resume acc)
  (if (null? hits)
      acc
      (let* ([hit (car hits)]
             [piece (and (>= (car hit) resume) (colorizer/piece text hit offset names? palette))])
        (if piece
            (colorizer/scan-hits (cdr hits) text offset names? palette
                                 (- (cadr piece) offset) (cons piece acc))
            (colorizer/scan-hits (cdr hits) text offset names? palette resume acc)))))

(define (colorizer/line-pieces text offset names? palette acc)
  (set-box! colorizer/*unclosed* #f)
  (colorizer/scan-hits (string-matches text
                                       (if names?
                                           (if palette
                                               colorizer/candidates-with-names-and-values
                                               colorizer/candidates-with-names)
                                           (if palette
                                               colorizer/candidates-with-values
                                               colorizer/candidates)))
                       text offset names? palette 0 acc))

;; ── Render budget ─────────────────────────────────────────────────────────────

;;; The pieces of `groups`, last first.
(define (colorizer/scan groups budget names? palette)
  (let loop ([groups groups] [left budget] [acc '()])
    (if (null? groups)
        acc
        (let lines ([texts (colorizer/group-lines (car groups))]
                    [offset (colorizer/group-offset (car groups))]
                    [left left]
                    [acc acc])
          (if (null? texts)
              (loop (cdr groups) left acc)
              (let* ([text (car texts)]
                     [len (string-length text)])
                (if (<= len left)
                    (lines (cdr texts) (+ offset len 1) (- left len)
                           (colorizer/line-pieces text offset names? palette acc))
                    (lines (cdr texts) (+ offset len 1) left acc))))))))
