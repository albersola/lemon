import { useId } from 'react'

type Props = {
  size?: number
  className?: string
}

export function LemonIcon({ size = 20, className }: Props) {
  const uid = useId()
  const bgId = `${uid}-bg`
  const shadowId = `${uid}-shadow`
  const cutId = `${uid}-cut`

  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 512 512"
      width={size}
      height={size}
      className={className}
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={bgId} x1="8%" y1="6%" x2="88%" y2="92%">
          <stop offset="0%" stopColor="#FFEE58" />
          <stop offset="38%" stopColor="#9BE02C" />
          <stop offset="100%" stopColor="#35B83C" />
        </linearGradient>
        <filter id={shadowId} x="-25%" y="-25%" width="150%" height="155%">
          <feDropShadow dx="0" dy="8" stdDeviation="9" floodColor="#195414" floodOpacity="0.34" />
        </filter>
        <mask id={cutId}>
          <rect width="512" height="512" fill="#FFFFFF" />
          <g transform="translate(256 256) rotate(-38)">
            <path
              fill="none"
              stroke="#000000"
              strokeWidth="16"
              strokeLinecap="round"
              d="M -56,-46 C -22,-68 18,-68 50,-50"
            />
          </g>
        </mask>
      </defs>

      <rect x="0" y="0" width="512" height="512" rx="116" ry="116" fill={`url(#${bgId})`} />
      <rect
        x="3"
        y="3"
        width="506"
        height="506"
        rx="113"
        ry="113"
        fill="none"
        stroke="#FFFFFF"
        strokeOpacity="0.24"
        strokeWidth="6"
      />

      <g filter={`url(#${shadowId})`} mask={`url(#${cutId})`}>
        <g transform="translate(256 256) rotate(-38)">
          <path
            fill="#FFFFFF"
            d="M 0,-108
               C 66,-108 112,-82 134,-39
               C 144,-20 160,-17 168,-10
               C 174,-5 174,5 168,10
               C 160,17 144,20 134,39
               C 112,82 66,108 0,108
               C -66,108 -112,82 -134,39
               C -144,20 -160,17 -168,10
               C -174,5 -174,-5 -168,-10
               C -160,-17 -144,-20 -134,-39
               C -112,-82 -66,-108 0,-108 Z"
          />
        </g>
      </g>
    </svg>
  )
}
