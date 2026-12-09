import clear from '@/assets/icons/weather/clear.svg'
import clearNight from '@/assets/icons/weather/clear-night.svg'
import partlyCloudy from '@/assets/icons/weather/partly-cloudy.svg'
import partlyCloudyNight from '@/assets/icons/weather/partly-cloudy-night.svg'
import cloudy from '@/assets/icons/weather/cloudy.svg'
import rain from '@/assets/icons/weather/rain.svg'
import thunderstorm from '@/assets/icons/weather/thunderstorm.svg'
import snow from '@/assets/icons/weather/snow.svg'
import wintryMix from '@/assets/icons/weather/wintry-mix.svg'
import fog from '@/assets/icons/weather/fog.svg'
import smokeDust from '@/assets/icons/weather/smoke-dust.svg'
import severe from '@/assets/icons/weather/severe.svg'
import hot from '@/assets/icons/weather/hot.svg'
import cold from '@/assets/icons/weather/cold.svg'

const WEATHER_ICONS = {
  clear,
  'partly-cloudy': partlyCloudy,
  cloudy,
  rain,
  thunderstorm,
  snow,
  'wintry-mix': wintryMix,
  fog,
  'smoke-dust': smokeDust,
  severe,
  hot,
  cold,
}

type WeatherCondition = keyof typeof WEATHER_ICONS

export function resolveNwsWeatherIcon(
  condition: string | null,
  isDaytime: boolean | null,
): string | undefined {
  if (!condition || !Object.prototype.hasOwnProperty.call(WEATHER_ICONS, condition)) {
    return undefined
  }

  if (isDaytime === false) {
    if (condition === 'clear') return clearNight
    if (condition === 'partly-cloudy') return partlyCloudyNight
  }

  return WEATHER_ICONS[condition as WeatherCondition]
}
